# Changelog

Notable changes to the ghes-site-admin-operator app (the container image), newest first. Entries are headed by the image version and its release date (KST).

## 0.1.0 (2026-12-03)

First release.

### Added

- `Team` custom resource: creates and renames a team, sets its description, privacy, notification setting, and parent team, and keeps its maintainers and members equal to the spec. `deletionPolicy` chooses whether deleting the resource deletes the team.
- `Organization` custom resource: gives listed users the owner or member role. Owners dropped from the spec are demoted only when the resource promoted them.
- `Organization.spec.organizationRoles`: grants organization roles, such as `security_manager`, to users and teams through the Organization Roles API, and revokes only the grants recorded in `status.organizationRoles`.
- Users without an active account (never signed in through SSO, or suspended) are listed in `status.waitingUsers` and retried every `WAITING_RESYNC_INTERVAL_SECONDS` until the account appears.
- Startup preflight: `GET /meta` and `GET /user` before the controllers start, retried on network errors, server errors, and rate limits (`PREFLIGHT_ATTEMPTS`, default 5). A rejected token or an unreachable GHES exits with code 1. A token without admin:org logs a warning.
- Conflict detection between resources that target the same team or organization.
- `/healthz`, `/readyz`, and `/metrics` on one port, with reconcile, membership change, and GitHub request metrics.
