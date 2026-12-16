# How it works

Team, Organization, PushMirror, and ActionsSync resources are cluster scoped.

## Reconcile triggers

| Trigger | When |
| --- | --- |
| Spec change | At once, on a new `metadata.generation`. Status and label edits do not trigger a pass |
| Deletion of a Team or PushMirror | At once, through the finalizer |
| Periodic resync | Team and Organization every `operator.resyncIntervalSeconds` (default 300), PushMirror every `spec.resyncIntervalSeconds` (default 300), ActionsSync every `spec.resyncIntervalSeconds` (default 3600). Undoes changes made on GitHub and GitLab |
| Waiting users | Every `operator.waitingResyncIntervalSeconds` (default 60) while `status.waitingUsers` is not empty |
| Error | After the delay GitHub returned on a rate limit, else after one minute |

## Validation

The CRDs reject these specs in the API server through the schema and CEL, so `kubectl apply` fails before the operator sees them. Logins, role names, and group paths compare case-insensitively, as the operator does.

| Kind | Rejected |
| --- | --- |
| Team | A login in both `maintainers` and `members`, or twice in one list. A blank `name`. A `parentTeam` that is the team itself. A `Secret` team with a `parentTeam`. A changed `organization`. More than 100 maintainers or 400 members |
| Organization | A role listed twice, ignoring case, spaces, and hyphens. A role grant with no user and no team. A changed `organization` |
| ActionsSync | No repository, or more than 100. Two entries with the same destination. A `name` or `destination` that is not `owner/name`. `resyncIntervalSeconds` outside 60 to 86400 |
| PushMirror | Neither or both of `gitlab.group` and `gitlab.allGroups`. An `exclude` entry that covers `gitlab.group` itself. `resyncIntervalSeconds` outside 30 to 86400. A changed source or `ghes.organization` |

Rules that need other objects, such as a `parentTeam` that does not exist, surface as a status condition instead.

## Users without an account

On an SSO instance a GHES account is created at the user's first sign-in. Before that, the operator finds no user (`GET /users/{login}` returns 404) and lists the login under `status.waitingUsers` with the reason `NotFound`. Suspended accounts wait the same way with the reason `Suspended`. Waiting users do not make the resource not ready. The `Ready` condition stays `True` with the reason `WaitingForUsers`.

A resource with waiting users is reconciled every `operator.waitingResyncIntervalSeconds` (default 60) instead of the full resync interval. The first pass after the account appears adds the user to the organization and the team with the declared role.

## Conflicts

Two Team resources for the same organization and team name, two Organization resources for the same organization, or two PushMirror resources for the same GHES organization, would fight over the same object. The oldest one owns it. The others report `Ready=False` with the reason `Conflict` and make no change on GitHub. Two ActionsSync resources conflict per repository instead, see [ActionsSync](actions-sync.md#conflicts).

## Status reasons

Team and Organization reasons are below. PushMirror and ActionsSync have their own, listed in [PushMirror](push-mirror.md#status) and [ActionsSync](actions-sync.md#status).

| Reason | Ready | Meaning |
| --- | --- | --- |
| `Synced` | True | GitHub matches the spec |
| `WaitingForUsers` | True | Everything else matches, some logins have no active account yet |
| `UsersNotApplied` | False | GitHub rejected some logins, see `status.failedUsers` |
| `ParentTeamNotFound` | False | `spec.parentTeam` does not exist |
| `Conflict` | False | Another resource owns the same team or organization |
| `RateLimited` | False | Retried after the delay GitHub returned |
| `GitHubError` | False | Credentials, network, or server error, retried after one minute |

## Conclusion

The API server rejects invalid specs, the oldest resource wins a conflict, and every resync undoes manual drift. Users without an account wait without making the resource not ready.
