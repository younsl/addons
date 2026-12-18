//! Gives the users listed in an `OrganizationSpec` their organization role,
//! then applies its organization role grants.

use std::collections::BTreeSet;

use super::{Error, Gate, failure, gate_new_login, roles};
use crate::crd::{OrganizationSpec, RoleGrantStatus, UserIssue};
use crate::github::{self, OrgRole};
use crate::membership::{OrgActual, lower, plan_org};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub owners: usize,
    pub members: usize,
    pub applied_owners: Vec<String>,
    pub pending: Vec<String>,
    pub organization_roles: Vec<RoleGrantStatus>,
    pub waiting: Vec<UserIssue>,
    pub failed: Vec<UserIssue>,
    pub changed: usize,
}

pub async fn apply(
    gh: &github::Client,
    spec: &OrganizationSpec,
    applied_owners: &[String],
    applied_roles: &[RoleGrantStatus],
) -> Result<Outcome, Error> {
    let org = spec.organization.as_str();
    let owners = lower(&spec.owners);
    let members: BTreeSet<String> = lower(&spec.members).difference(&owners).cloned().collect();
    let applied = lower(applied_owners);

    let mut actual = OrgActual {
        admins: lower(&gh.list_org_members(org, OrgRole::Admin).await?),
        members: lower(&gh.list_org_members(org, OrgRole::Member).await?),
        pending: lower(&gh.list_org_invitations(org).await?),
    };

    let mut waiting = Vec::new();
    let mut failed = Vec::new();
    let mut changed = 0;
    for change in plan_org(&owners, &members, &applied, &actual) {
        let login = change.login;
        if change.joins {
            match gate_new_login(gh, org, &login, false).await? {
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
        match gh.set_org_membership(org, &login, change.role).await {
            Ok(m) => {
                changed += 1;
                actual.admins.remove(&login);
                actual.members.remove(&login);
                if m.state == "pending" {
                    actual.pending.insert(login);
                } else if m.role == OrgRole::Admin.as_str() {
                    actual.admins.insert(login);
                } else {
                    actual.members.insert(login);
                }
            }
            Err(e) if e.is_user_scoped() => failed.push(failure(&login, &e)),
            Err(e) => return Err(e.into()),
        }
    }

    let granted = roles::apply(gh, org, &spec.organization_roles, applied_roles).await?;
    for issue in granted.waiting {
        if !waiting.iter().any(|w: &UserIssue| w.login == issue.login) {
            waiting.push(issue);
        }
    }
    failed.extend(granted.failed);
    changed += granted.changed;

    let tracked: BTreeSet<String> = owners.union(&applied).cloned().collect();
    Ok(Outcome {
        owners: owners.intersection(&actual.admins).count(),
        members: members
            .iter()
            .filter(|l| actual.admins.contains(*l) || actual.members.contains(*l))
            .count(),
        applied_owners: tracked.intersection(&actual.admins).cloned().collect(),
        pending: owners
            .union(&members)
            .filter(|l| actual.pending.contains(*l))
            .cloned()
            .collect(),
        organization_roles: granted.grants,
        waiting,
        failed,
        changed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::testing;
    use serde_json::{Value, json};
    use wiremock::matchers::{body_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const ORG: &str = "/api/v3/orgs/acme";

    fn spec(owners: &[&str], members: &[&str]) -> OrganizationSpec {
        OrganizationSpec {
            organization: "acme".into(),
            owners: owners.iter().map(|s| (*s).to_string()).collect(),
            members: members.iter().map(|s| (*s).to_string()).collect(),
            organization_roles: vec![],
        }
    }

    async fn lists(server: &MockServer, admins: Value, members: Value, invitations: Value) {
        for (role, body) in [("admin", admins), ("member", members)] {
            Mock::given(method("GET"))
                .and(path(format!("{ORG}/members")))
                .and(query_param("role", role))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path(format!("{ORG}/invitations")))
            .respond_with(ResponseTemplate::new(200).set_body_json(invitations))
            .mount(server)
            .await;
    }

    async fn account(server: &MockServer, login: &str, status: u16) {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/users/{login}")))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({"login": login})))
            .mount(server)
            .await;
    }

    async fn put(server: &MockServer, login: &str, role: &str, status: u16, state: &str) {
        Mock::given(method("PUT"))
            .and(path(format!("{ORG}/memberships/{login}")))
            .and(body_json(json!({"role": role})))
            .respond_with(
                ResponseTemplate::new(status).set_body_json(json!({"state": state, "role": role})),
            )
            .expect(1)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn applies_roles_and_waits_for_first_sign_in() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());
        lists(
            &server,
            json!([{"login": "root"}, {"login": "Former"}]),
            json!([{"login": "bob"}]),
            json!([]),
        )
        .await;
        account(&server, "newowner", 200).await;
        account(&server, "carol", 200).await;
        account(&server, "ghost", 404).await;
        account(&server, "blocked", 200).await;
        put(&server, "bob", "admin", 200, "active").await;
        put(&server, "newowner", "admin", 200, "active").await;
        put(&server, "carol", "member", 200, "pending").await;
        put(&server, "former", "member", 200, "active").await;
        put(&server, "blocked", "member", 422, "x").await;

        let out = apply(
            &gh,
            &spec(&["Bob", "newowner"], &["carol", "ghost", "blocked", "root"]),
            &["former".to_string()],
            &[],
        )
        .await
        .unwrap();
        assert_eq!(out.owners, 2);
        assert_eq!(out.members, 1, "root is a member through its owner role");
        assert_eq!(out.applied_owners, vec!["bob", "newowner"]);
        assert_eq!(out.pending, vec!["carol"]);
        assert_eq!(
            out.waiting,
            vec![UserIssue {
                login: "ghost".into(),
                reason: "NotFound".into()
            }]
        );
        assert_eq!(out.failed.len(), 1);
        assert_eq!(out.failed[0].login, "blocked");
        assert_eq!(out.changed, 4);
    }

    #[tokio::test]
    async fn waiting_user_joins_after_first_sign_in() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());
        lists(&server, json!([]), json!([]), json!([])).await;
        account(&server, "late", 404).await;

        let out = apply(&gh, &spec(&[], &["late"]), &[], &[]).await.unwrap();
        assert_eq!(out.waiting.len(), 1);
        assert_eq!(out.changed, 0);

        server.reset().await;
        lists(&server, json!([]), json!([]), json!([])).await;
        account(&server, "late", 200).await;
        put(&server, "late", "member", 200, "active").await;

        let out = apply(&gh, &spec(&[], &["late"]), &[], &[]).await.unwrap();
        assert_eq!(out.waiting, vec![]);
        assert_eq!(out.members, 1);
    }

    #[tokio::test]
    async fn server_errors_stop_the_pass() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());
        lists(&server, json!([]), json!([]), json!([])).await;
        account(&server, "alice", 200).await;
        put(&server, "alice", "admin", 500, "x").await;

        let err = apply(&gh, &spec(&["alice"], &[]), &[], &[])
            .await
            .unwrap_err();
        assert_eq!(err.reason(), "GitHubError");
    }
}
