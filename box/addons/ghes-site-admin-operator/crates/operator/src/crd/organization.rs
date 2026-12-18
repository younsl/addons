//! The `Organization` custom resource: the organization role of listed users.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::{CustomResource, KubeSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{LOGIN_PATTERN, UserIssue};

/// Declares the role of listed users in a GitHub Enterprise Server
/// organization. Users outside the lists are left alone.
#[derive(CustomResource, KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[kube(
    group = "ghes-site-admin-operator.sh",
    version = "v1alpha1",
    kind = "Organization",
    plural = "organizations",
    singular = "organization",
    shortname = "ghorg",
    status = "OrganizationStatus",
    derive = "PartialEq",
    doc = "Declares the owners and members of a GitHub Enterprise Server organization.",
    printcolumn = r#"{"name":"Organization","type":"string","jsonPath":".spec.organization"}"#,
    printcolumn = r#"{"name":"Owners","type":"integer","jsonPath":".status.owners"}"#,
    printcolumn = r#"{"name":"Members","type":"integer","jsonPath":".status.members"}"#,
    printcolumn = r#"{"name":"Waiting","type":"integer","jsonPath":".status.waiting"}"#,
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Reason","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].reason","priority":1}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[cfg_attr(test, kube(cel))]
#[serde(rename_all = "camelCase")]
pub struct OrganizationSpec {
    /// The organization login. Immutable.
    #[schemars(regex(pattern = LOGIN_PATTERN), length(max = 39))]
    #[x_kube(validation = Rule::new("self == oldSelf").message("organization is immutable"))]
    pub organization: String,
    /// Logins with the owner (`admin`) role. A login dropped from this list
    /// is demoted to member, but only when this resource made it an owner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        length(max = 500),
        inner(regex(pattern = LOGIN_PATTERN), length(max = 39)),
        extend("x-kubernetes-list-type" = "set")
    )]
    pub owners: Vec<String>,
    /// Logins that must belong to the organization. An owner listed here
    /// stays an owner. Logins compare case-insensitively.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        length(max = 10000),
        inner(regex(pattern = LOGIN_PATTERN), length(max = 39)),
        extend("x-kubernetes-list-type" = "set")
    )]
    pub members: Vec<String>,
    /// Organization roles, such as `security_manager`, granted to users and
    /// teams. A user is made an organization member first. Only grants this
    /// resource made are revoked when they leave the spec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = 50))]
    #[x_kube(validation = Rule::new("self.all(a, self.exists_one(b, b.role.trim().lowerAscii().replace(' ', '_').replace('-', '_') == a.role.trim().lowerAscii().replace(' ', '_').replace('-', '_')))").message("each role may be listed once, ignoring case, spaces, and hyphens"))]
    pub organization_roles: Vec<RoleGrant>,
}

/// One organization role and who holds it.
#[derive(KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[x_kube(validation = Rule::new("has(self.users) || has(self.teams)").message("a role grant lists at least one user or team"))]
#[serde(rename_all = "camelCase")]
pub struct RoleGrant {
    /// The role name as GHES lists it, such as `security_manager` or a
    /// custom role. Matching ignores case, spaces, and hyphens.
    #[schemars(length(min = 1, max = 100))]
    pub role: String,
    /// Logins that hold the role.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        length(max = 500),
        inner(regex(pattern = LOGIN_PATTERN), length(max = 39)),
        extend("x-kubernetes-list-type" = "set")
    )]
    pub users: Vec<String>,
    /// Slugs of teams that hold the role.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        length(max = 100),
        inner(regex(pattern = r"^[a-z0-9][a-z0-9._-]*$"), length(max = 255)),
        extend("x-kubernetes-list-type" = "set")
    )]
    pub teams: Vec<String>,
}

/// The holders of one role that this resource granted.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RoleGrantStatus {
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub users: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<String>,
}

/// What the operator last observed and applied.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OrganizationStatus {
    /// The `metadata.generation` the status was computed from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// Listed owners holding the owner role after the last sync.
    #[serde(default)]
    pub owners: i32,
    /// Listed members in the organization after the last sync.
    #[serde(default)]
    pub members: i32,
    /// Logins this resource holds as owners. Only these are demoted when
    /// they leave `spec.owners`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applied_owners: Vec<String>,
    /// Logins whose organization invitation is still pending.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_invitations: Vec<String>,
    /// Role grants this resource holds. Only these are revoked when they
    /// leave `spec.organizationRoles`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub organization_roles: Vec<RoleGrantStatus>,
    /// Listed logins with no usable account yet.
    #[serde(default)]
    pub waiting: i32,
    /// Listed logins with no usable account yet: never signed in
    /// (`NotFound`) or `Suspended`. Retried until the account appears.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_users: Vec<UserIssue>,
    /// Logins, `@org/team` slugs, and `role/<name>` entries the last sync
    /// could not apply, with the reason.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_users: Vec<UserIssue>,
    /// When the last sync finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_time: Option<Time>,
    /// `Ready` reports whether GitHub matches the spec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kube::CustomResourceExt as _;

    #[test]
    fn crd_is_cluster_scoped_and_immutable_by_org() {
        let crd = Organization::crd();
        assert_eq!(crd.spec.scope, "Cluster");
        assert_eq!(crd.spec.names.plural, "organizations");
        let schema = serde_json::to_string(&crd.spec.versions[0].schema).unwrap();
        assert!(schema.contains("organization is immutable"), "{schema}");
        assert!(schema.contains("each role may be listed once"), "{schema}");
    }

    #[test]
    fn lists_default_to_empty() {
        let spec: OrganizationSpec =
            serde_json::from_value(serde_json::json!({"organization": "acme"})).unwrap();
        assert_eq!(spec.owners, Vec::<String>::new());
        assert_eq!(spec.members, Vec::<String>::new());
        assert_eq!(spec.organization_roles, vec![]);
    }

    fn org(spec: serde_json::Value) -> Organization {
        let mut base = serde_json::json!({"organization": "acme"});
        if let (serde_json::Value::Object(b), serde_json::Value::Object(o)) = (&mut base, spec) {
            b.extend(o);
        }
        Organization::new("acme", serde_json::from_value(base).unwrap())
    }

    #[test]
    fn cel_checks_role_grants() {
        org(serde_json::json!({"organizationRoles": [
            {"role": "security_manager", "teams": ["security"]},
            {"role": "ci-cd admin", "users": ["dave"]}
        ]}))
        .validate_cel()
        .unwrap();

        let err = org(serde_json::json!({"organizationRoles": [
            {"role": "security_manager", "teams": ["security"]},
            {"role": "Security-Manager", "users": ["dave"]}
        ]}))
        .validate_cel()
        .unwrap_err();
        assert!(
            err.to_string().contains("each role may be listed once"),
            "{err}"
        );

        let err = org(serde_json::json!({"organizationRoles": [{"role": "security_manager"}]}))
            .validate_cel()
            .unwrap_err();
        assert!(
            err.to_string().contains("at least one user or team"),
            "{err}"
        );
    }

    #[test]
    fn cel_keeps_the_organization() {
        let old = org(serde_json::json!({}));
        let mut new = old.clone();
        new.spec.organization = "other".into();
        let err = new.validate_cel_update(&old).unwrap_err();
        assert!(
            err.to_string().contains("organization is immutable"),
            "{err}"
        );
    }
}
