//! Grants organization roles, such as `security_manager`, to users and
//! teams, and revokes the grants this resource made once they leave the spec.

use std::collections::{BTreeMap, BTreeSet};

use super::{Error, Gate, failure, gate_new_login};
use crate::crd::{RoleGrant, RoleGrantStatus, UserIssue};
use crate::github::{self, OrgRoleInfo};
use crate::membership::lower;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub grants: Vec<RoleGrantStatus>,
    pub waiting: Vec<UserIssue>,
    pub failed: Vec<UserIssue>,
    pub changed: usize,
}

/// Role names compare ignoring case, spaces, and hyphens, so
/// `Security Manager` finds `security_manager`.
pub fn normalize(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| match c {
            ' ' | '-' => '_',
            c => c.to_ascii_lowercase(),
        })
        .collect()
}

fn find_role(roles: &[OrgRoleInfo], name: &str) -> Option<i64> {
    let key = normalize(name);
    roles
        .iter()
        .find(|r| normalize(&r.name) == key)
        .map(|r| r.id)
}

struct Work<'a> {
    gh: &'a github::Client,
    org: &'a str,
    out: Outcome,
}

impl Work<'_> {
    fn record(&mut self, subject: &str, err: github::Error) -> Result<(), Error> {
        if err.is_user_scoped() {
            self.out.failed.push(failure(subject, &err));
            Ok(())
        } else {
            Err(err.into())
        }
    }

    async fn users(
        &mut self,
        role_id: i64,
        desired: &BTreeSet<String>,
        applied: &mut BTreeSet<String>,
    ) -> Result<(), Error> {
        for login in desired {
            if !applied.contains(login) {
                match gate_new_login(self.gh, self.org, login, true).await? {
                    Gate::Ready => {}
                    Gate::Waiting(issue) => {
                        self.out.waiting.push(issue);
                        continue;
                    }
                    Gate::Failed(issue) => {
                        self.out.failed.push(issue);
                        continue;
                    }
                }
            }
            match self.gh.assign_org_role_user(self.org, login, role_id).await {
                Ok(()) => {
                    if applied.insert(login.clone()) {
                        self.out.changed += 1;
                    }
                }
                Err(e) => self.record(login, e)?,
            }
        }
        let stale: Vec<String> = applied.difference(desired).cloned().collect();
        for login in stale {
            match self
                .gh
                .remove_org_role_user(self.org, &login, role_id)
                .await
            {
                Ok(()) => {
                    applied.remove(&login);
                    self.out.changed += 1;
                }
                Err(e) => self.record(&login, e)?,
            }
        }
        Ok(())
    }

    async fn teams(
        &mut self,
        role_id: i64,
        desired: &BTreeSet<String>,
        applied: &mut BTreeSet<String>,
    ) -> Result<(), Error> {
        for slug in desired {
            match self.gh.assign_org_role_team(self.org, slug, role_id).await {
                Ok(()) => {
                    if applied.insert(slug.clone()) {
                        self.out.changed += 1;
                    }
                }
                Err(e) => self.record(&format!("@{}/{slug}", self.org), e)?,
            }
        }
        let stale: Vec<String> = applied.difference(desired).cloned().collect();
        for slug in stale {
            match self.gh.remove_org_role_team(self.org, &slug, role_id).await {
                Ok(()) => {
                    applied.remove(&slug);
                    self.out.changed += 1;
                }
                Err(e) => self.record(&format!("@{}/{slug}", self.org), e)?,
            }
        }
        Ok(())
    }
}

pub async fn apply(
    gh: &github::Client,
    org: &str,
    desired: &[RoleGrant],
    prev: &[RoleGrantStatus],
) -> Result<Outcome, Error> {
    let held = prev
        .iter()
        .any(|p| !p.users.is_empty() || !p.teams.is_empty());
    if desired.is_empty() && !held {
        return Ok(Outcome::default());
    }
    let roles = gh.list_org_roles(org).await?;

    let mut keys: BTreeMap<String, (Option<&RoleGrant>, Option<&RoleGrantStatus>)> =
        BTreeMap::new();
    for g in desired {
        keys.entry(normalize(&g.role)).or_default().0 = Some(g);
    }
    for p in prev {
        keys.entry(normalize(&p.role)).or_default().1 = Some(p);
    }

    let mut work = Work {
        gh,
        org,
        out: Outcome::default(),
    };
    for (grant, before) in keys.into_values() {
        let name = grant.map_or_else(
            || before.map_or_default(|b| b.role.clone()),
            |g| g.role.clone(),
        );
        let found = find_role(&roles, &name);
        let resolved = if grant.is_some() {
            found
        } else {
            found.or_else(|| before.and_then(|b| b.role_id))
        };
        let Some(role_id) = resolved else {
            if grant.is_some() {
                work.out.failed.push(UserIssue {
                    login: format!("role/{name}"),
                    reason: "organization role not found".into(),
                });
            }
            work.out.grants.extend(before.cloned());
            continue;
        };

        let mut users = before.map_or_default(|b| lower(&b.users));
        let mut teams: BTreeSet<String> =
            before.map_or_default(|b| b.teams.iter().cloned().collect());
        let want_users = grant.map_or_default(|g| lower(&g.users));
        let want_teams: BTreeSet<String> =
            grant.map_or_default(|g| g.teams.iter().cloned().collect());

        work.users(role_id, &want_users, &mut users).await?;
        work.teams(role_id, &want_teams, &mut teams).await?;

        if grant.is_some() || !users.is_empty() || !teams.is_empty() {
            work.out.grants.push(RoleGrantStatus {
                role: name,
                role_id: Some(role_id),
                users: users.into_iter().collect(),
                teams: teams.into_iter().collect(),
            });
        }
    }
    Ok(work.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::testing;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const ROLES: &str = "/api/v3/orgs/acme/organization-roles";

    fn grant(role: &str, users: &[&str], teams: &[&str]) -> RoleGrant {
        RoleGrant {
            role: role.into(),
            users: users.iter().map(|s| (*s).to_string()).collect(),
            teams: teams.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    async fn setup() -> (MockServer, github::Client) {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(ROLES))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "total_count": 1,
                "roles": [{"id": 8, "name": "security_manager"}]
            })))
            .mount(&server)
            .await;
        let gh = testing::client(&server.uri());
        (server, gh)
    }

    async fn ok(server: &MockServer, verb: &str, p: &str, times: u64) {
        Mock::given(method(verb))
            .and(path(format!("{ROLES}{p}")))
            .respond_with(ResponseTemplate::new(204))
            .expect(times)
            .mount(server)
            .await;
    }

    async fn account(server: &MockServer, login: &str, status: u16) {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/users/{login}")))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({"login": login})))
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

    #[test]
    fn names_normalize() {
        assert_eq!(normalize(" Security Manager "), "security_manager");
        assert_eq!(normalize("security-manager"), "security_manager");
        let roles = vec![OrgRoleInfo {
            id: 8,
            name: "security_manager".into(),
        }];
        assert_eq!(find_role(&roles, "Security Manager"), Some(8));
        assert_eq!(find_role(&roles, "auditor"), None);
    }

    #[tokio::test]
    async fn nothing_to_do_skips_the_role_lookup() {
        crate::install_crypto_provider();
        let gh = testing::client("http://127.0.0.1:1");
        let out = apply(&gh, "acme", &[], &[]).await.unwrap();
        assert_eq!(out, Outcome::default());
    }

    #[tokio::test]
    async fn grants_users_and_teams_and_waits_for_new_accounts() {
        let (server, gh) = setup().await;
        account(&server, "alice", 200).await;
        account(&server, "ghost", 404).await;
        ok(&server, "PUT", "/users/alice/8", 1).await;
        ok(&server, "PUT", "/teams/security/8", 1).await;

        let out = apply(
            &gh,
            "acme",
            &[grant(
                "Security Manager",
                &["Alice", "ghost"],
                &["security"],
            )],
            &[],
        )
        .await
        .unwrap();
        assert_eq!(
            out.grants,
            vec![RoleGrantStatus {
                role: "Security Manager".into(),
                role_id: Some(8),
                users: vec!["alice".into()],
                teams: vec!["security".into()],
            }]
        );
        assert_eq!(out.waiting.len(), 1);
        assert_eq!(out.waiting[0].login, "ghost");
        assert_eq!(out.changed, 2);
    }

    #[tokio::test]
    async fn revokes_only_its_own_grants() {
        let (server, gh) = setup().await;
        ok(&server, "PUT", "/users/alice/8", 1).await;
        ok(&server, "DELETE", "/users/bob/8", 1).await;
        ok(&server, "DELETE", "/teams/old/8", 1).await;
        ok(&server, "DELETE", "/teams/legacy/8", 1).await;

        let prev = vec![
            RoleGrantStatus {
                role: "security_manager".into(),
                role_id: Some(8),
                users: vec!["alice".into(), "bob".into()],
                teams: vec!["old".into()],
            },
            RoleGrantStatus {
                role: "dropped_role".into(),
                role_id: Some(8),
                users: vec![],
                teams: vec!["legacy".into()],
            },
        ];
        let out = apply(
            &gh,
            "acme",
            &[grant("security_manager", &["alice"], &[])],
            &prev,
        )
        .await
        .unwrap();
        assert_eq!(out.grants.len(), 1);
        assert_eq!(out.grants[0].users, vec!["alice"]);
        assert_eq!(out.grants[0].teams, Vec::<String>::new());
        assert_eq!(out.changed, 3);
    }

    #[tokio::test]
    async fn unknown_role_and_missing_team_are_reported() {
        let (server, gh) = setup().await;
        Mock::given(method("PUT"))
            .and(path(format!("{ROLES}/teams/nope/8")))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})))
            .mount(&server)
            .await;

        let prev = vec![RoleGrantStatus {
            role: "auditor".into(),
            role_id: None,
            users: vec!["kept".into()],
            teams: vec![],
        }];
        let out = apply(
            &gh,
            "acme",
            &[
                grant("auditor", &[], &[]),
                grant("security_manager", &[], &["nope"]),
            ],
            &prev,
        )
        .await
        .unwrap();
        let subjects: Vec<&str> = out.failed.iter().map(|f| f.login.as_str()).collect();
        assert_eq!(subjects, vec!["role/auditor", "@acme/nope"]);
        assert_eq!(
            out.grants[0].users,
            vec!["kept"],
            "a lost role keeps its record"
        );
        assert_eq!(out.grants[1].teams, Vec::<String>::new());
    }

    #[tokio::test]
    async fn server_errors_stop_the_pass() {
        let (server, gh) = setup().await;
        Mock::given(method("PUT"))
            .and(path(format!("{ROLES}/teams/sec/8")))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let err = apply(
            &gh,
            "acme",
            &[grant("security_manager", &[], &["sec"])],
            &[],
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason(), "GitHubError");
    }
}
