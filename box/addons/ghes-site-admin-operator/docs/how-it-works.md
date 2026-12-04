# How it works

Team and Organization resources are cluster scoped.

## Reconcile triggers

| Trigger | When |
| --- | --- |
| Spec change | At once, on a new `metadata.generation`. Status and label edits do not trigger a pass |
| Deletion of a Team | At once, through the finalizer |
| Periodic resync | Every `operator.resyncIntervalSeconds` (default 300), which undoes changes made on GitHub |
| Waiting users | Every `operator.waitingResyncIntervalSeconds` (default 60) while `status.waitingUsers` is not empty |
| Error | After the delay GitHub returned on a rate limit, else after one minute |

## Users without an account

On an SSO instance a GHES account is created at the user's first sign-in. Before that, the operator finds no user (`GET /users/{login}` returns 404) and lists the login under `status.waitingUsers` with the reason `NotFound`. Suspended accounts wait the same way with the reason `Suspended`. Waiting users do not make the resource not ready. The `Ready` condition stays `True` with the reason `WaitingForUsers`.

A resource with waiting users is reconciled every `operator.waitingResyncIntervalSeconds` (default 60) instead of the full resync interval. The first pass after the account appears adds the user to the organization and the team with the declared role.

## Conflicts

Two Team resources for the same organization and team name, or two Organization resources for the same organization, would fight over the same object. The oldest one owns it. The others report `Ready=False` with the reason `Conflict` and make no change on GitHub.

## Status reasons

| Reason | Ready | Meaning |
| --- | --- | --- |
| `Synced` | True | GitHub matches the spec |
| `WaitingForUsers` | True | Everything else matches, some logins have no active account yet |
| `UsersNotApplied` | False | GitHub rejected some logins, see `status.failedUsers` |
| `ParentTeamNotFound` | False | `spec.parentTeam` does not exist |
| `Conflict` | False | Another resource owns the same team or organization |
| `RateLimited` | False | Retried after the delay GitHub returned |
| `GitHubError` | False | Credentials, network, or server error, retried after one minute |
