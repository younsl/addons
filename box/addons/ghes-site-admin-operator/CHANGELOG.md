# Changelog

Notable changes to the ghes-site-admin-operator app (the container image), newest first. Entries are headed by the image version and its release date (KST).

## 0.4.0 (2026-12-18)

The image was rebuilt at the same version on 2026-12-28 and 2026-12-29 with the migration status, the console links, the spec viewer, the CI/CD files, and the entries under Fixed.

### Added

- Web console on its own port (`CONSOLE_PORT`, default 8081), apart from probes and metrics on 8080. It shows the sync status of every Team, Organization, PushMirror, and ActionsSync resource with drill-down from an overview to each resource's members, roles, mirrors, or repositories, and queues a sync of one resource or a whole kind ahead of the resync interval. The React bundle is embedded in the binary, so the image stays a single container. See [docs/console.md](docs/console.md).
- The Teams list in the console is a tree of each organization's teams built from `parentTeam`, with subteam counts and failures on each parent row and the full path on each team's page.
- Server-side search in the console: plain text matches a substring, `/pattern/` is a case-insensitive regular expression.
- `CONSOLE_MANUAL_SYNC=false` leaves the console read-only, and `CONSOLE_ENABLED=false` turns it off.
- Optional console TLS from `CONSOLE_TLS_CERT_FILE` and `CONSOLE_TLS_KEY_FILE`: TLS 1.3 only, X25519MLKEM768 post-quantum key exchange preferred with X25519 as the fallback, and a renewed certificate applied without a restart.
- OpenAPI document of the console API at `/api/openapi.json`.
- Console links that open the named object in a new tab: the GHES host badge in the header, the GitLab group and GHES organization of a resource, each GitLab project, GHES repository, and synced action, and the GHES profile of every member that has an account.
- Migration status from GitLab to GHES, drilling down from every PushMirror on the Overview to its GitLab groups and their projects. Each project is In sync, Migrated, Pending, Paused, Failed, or Excluded, and a project excluded from the mirror that exists on GHES shows as Migrated. The CRD is unchanged. See [docs/console.md](docs/console.md#migration-status).
- `group` and `stage` parameters and the `migration` and `level` fields in the console API.
- GitLab and GHES icons on the source and destination of a push mirror.
- An arrow between the source and repository columns shows the direction of a mirror or copy, and the repository shows its organization.
- Line numbers and syntax highlighting in the spec viewer.
- Each project of a PushMirror shows in the console whether it has a GitLab CI file and GitHub Actions workflows, on GitLab and on GHES, and links to the file. The console API returns them as `ci` and `targetCi`. The CRD is unchanged. See [docs/console.md](docs/console.md#cicd-files).

### Changed

- The source is a Cargo workspace with `crates/operator` and `crates/ui`. The Dockerfile moved to `crates/operator/Dockerfile`.
- The spec moved from the bottom of a resource page to right below its summary, folded by default. It opens at full height, so only long lines scroll.
- The header shows the controller status and the operator version as one badge, with the commit and build date in its tooltip.

### Fixed

- A project that has a mirror and also failed the last pass shows once in the console instead of twice.
- The search box on a resource page keeps its focus while results load, and an invalid pattern shows its error.
- Tooltips are no longer cut off at the edge of a card, such as the one on a locked sync button.
- The tables on resource pages scroll sideways on narrow screens instead of misaligning their headers.
- Project and repository names on resource pages always show in full. Their columns are wider, and a name that still does not fit wraps.

## 0.3.0 (2026-12-16)

### Added

- `ActionsSync` custom resource: copies action repositories from GitHub.com into GHES with every branch and tag, the way the actions-sync tool does. A missing organization (site administrator token) and repository are created, refs that differ are force-updated in one push, and the source's default branch is set. An existing repository receives pushes only when it is empty, already recorded, or `adoptExistingRepositories` is set. `visibility: Internal` also opens the actions to the whole enterprise.
- Git transfer over protocol v2 (`ls-refs`, `fetch`) on the source and `receive-pack` on GHES, with the pack streamed from one to the other without a Git binary, a working tree, or buffering in memory. Each pass sends the destination's refs as already present, so only new objects travel, and an unchanged repository costs four requests.
- `ACTIONS_SYNC_SOURCE_URL` (default `https://github.com`) and `ACTIONS_SYNC_SOURCE_TOKEN` settings, and the `actions_sync_changes_total` metric.
- `PushMirror.spec.syncOptions.topics` (default `false`) gives each GHES repository the topics of its GitLab project, converted to valid GitHub topic names. The applied topics are recorded in `status.mirrors[].topics`, and GHES is called again only when GitLab's topics change.
- `PushMirror.status.projects` counts the source projects after exclusions, shown as the `Projects` column left of `Mirrored`.

### Fixed

- A PushMirror pass that stops on a server error or rate limit now records the mirrors it created before stopping. They used to be dropped from `status.mirrors`, so the next pass took their repositories, which already had the pushed content, for unrelated ones and reported them until `ghes.adoptExistingRepositories` was set.

## 0.2.1 (2026-12-09)

### Fixed

- Organization and Team no longer fail on GHES with SAML, LDAP, or CAS authentication. Those instances have no invitations and answer 404 on the invitations API, which is now read as no pending invitations.
- PushMirror gives each GHES repository the default branch of its GitLab project once GitLab reports a successful push. GHES used to pick the default branch from the first push, which often differed. The matched branch is recorded in `status.mirrors[].defaultBranch`, and a branch not on GHES yet is retried on the next pass.

### Changed

- TLS 1.3 handshakes offer the hybrid post-quantum key exchange X25519MLKEM768 first (rustls `prefer-post-quantum`). Peers without it fall back to X25519 with no extra round trip. The image is rebuilt at the same version.

## 0.2.0 (2026-12-07)

### Added

- `PushMirror` custom resource: migrates GitLab projects into one GHES organization through GitLab push mirrors. The source is one group with every subgroup (`gitlab.group`) or every group the token can see (`gitlab.allGroups`). Each project gets a repository named after its path, push access for the mirror user, and a push mirror with a forced first push.
- An existing repository receives pushes only when it is empty, already recorded by the resource, or `ghes.adoptExistingRepositories` is set, so an unrelated repository with the same name is never overwritten.
- `gitlab.exclude` skips projects by path or full path, and groups with everything below them. Projects that share a path are reported instead of mirrored.
- A rotated mirror token is detected through `status.credentialFingerprint` and replaces every mirror. Deleting the resource removes its mirrors through a finalizer and keeps the repositories.
- `GITLAB_URL`, `GITLAB_TOKEN`, `GITLAB_CA_FILE`, and `GHES_MIRROR_TOKEN` settings.
- `PushMirror.spec.resyncIntervalSeconds` (30 to 86400, default 300 in the CRD) sets the interval between passes per resource.
- CEL rules for Team (case-insensitive duplicate and overlapping logins, blank `name`, a team as its own `parentTeam`), Organization (a role listed twice, a role grant without users or teams), and PushMirror (an `exclude` that covers `gitlab.group`).
- `mirror_changes_total` and `gitlab_requests_total` metrics.

### Changed

- Preflight runs in order before any controller starts: GitLab reachability and the `api` scope, then the GHES operator token (`admin:org`, plus `repo` with GitLab), then the GHES mirror token (`repo`, `workflow`). A known missing scope exits with code 1 instead of logging a warning.
- Team `maintainers` are limited to 100 and `members` to 400, which keeps the case-insensitive CEL checks within the API server cost budget.
- [kube](https://github.com/kube-rs/kube) 5.3.0.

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
