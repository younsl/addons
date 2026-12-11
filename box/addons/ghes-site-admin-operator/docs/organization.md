# Organization

An Organization resource gives listed users the owner or member role and grants organization roles to users and teams. See [organization.yaml](../examples/organization.yaml).

## Owners and members

- Each owner gets the `admin` role and each member the `member` role. A member that is already an owner stays an owner.
- Users the resource does not list are never touched. Deleting the resource changes nothing on GitHub.
- An owner dropped from `spec.owners` is demoted to member only when it appears in `status.appliedOwners`, which records the owners this resource holds. An owner promoted by hand is never demoted.

## Organization roles

`spec.organizationRoles` grants [organization roles](https://docs.github.com/en/enterprise-server@latest/organizations/managing-peoples-access-to-your-organization-with-roles/using-organization-roles) through the Organization Roles API, which GHES 3.20 and later use for the security manager role.

```yaml
spec:
  organization: acme
  organizationRoles:
    - role: security_manager
      users: ["dave"]
      teams: ["security"]
```

- `role` is looked up by name in `GET /orgs/{org}/organization-roles`, ignoring case, spaces, and hyphens, so a custom role works the same way. A name GHES does not list fails with `role/<name>` in `status.failedUsers`.
- A user is made an organization member first and waits like any other login until its account exists. A team must already exist, as a Team resource or by hand.
- `status.organizationRoles` records the grants this resource made. Only those are revoked when a user, a team, or a whole role leaves the spec. Grants made by hand are never revoked.
- Deleting the resource leaves every grant in place.

Examples: [security-manager-team.yaml](../examples/security-manager-team.yaml) grants the role to a team, [security-manager-user.yaml](../examples/security-manager-user.yaml) to individual users.

## Conclusion

An Organization resource grants roles and takes back only what its status records as its own. Unlisted users and manual grants stay untouched, and deleting the resource changes nothing on GitHub.
