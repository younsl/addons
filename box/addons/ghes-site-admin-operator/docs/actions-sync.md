# ActionsSync

An ActionsSync resource copies action repositories from GitHub.com into GHES, the way GitHub's [actions-sync](https://github.com/actions/actions-sync) tool does, so workflows on an instance without [GitHub Connect](https://docs.github.com/en/enterprise-server/admin/managing-github-actions-for-your-enterprise/managing-access-to-actions-from-githubcom/manually-syncing-actions-from-githubcom) can use them. Every branch and tag of each listed repository is copied, and each pass copies only what changed. See [actions-sync.yaml](../examples/actions-sync.yaml).

```yaml
spec:
  repositories:
    - name: actions/checkout
    - name: actions/setup-node
    - name: docker/login-action
      destination: actions-mirror/login-action
```

| Entry | GHES repository | Workflow reference |
| --- | --- | --- |
| `name: actions/checkout` | `actions/checkout` | `uses: actions/checkout@v4`, unchanged |
| `name: docker/login-action`, `destination: actions-mirror/login-action` | `actions-mirror/login-action` | `uses: actions-mirror/login-action@v3` |

## Setup

ActionsSync needs no extra setting, and every ActionsSync resource works once the operator runs. The source defaults to GitHub.com and is read anonymously.

| Setting | Chart value | Requirement |
| --- | --- | --- |
| `GHES_TOKEN` | `ghes.existingSecret` | `repo` and `workflow` scopes to push, since GHES rejects a push that changes `.github/workflows` without `workflow`. A site administrator with the `site_admin` scope to create missing organizations |
| `ACTIONS_SYNC_SOURCE_URL` | `actionsSync.sourceUrl` | Web root of the source, `https://github.com` by default |
| `ACTIONS_SYNC_SOURCE_TOKEN` | `actionsSync.existingSecret` | Optional. Reads private source repositories and avoids anonymous limits |

The operator pushes with `GHES_TOKEN` under its own login. A token whose known scopes lack `repo` or `workflow` logs a warning at start, and every ActionsSync resource reports `MissingScopes` without touching GHES. Team, Organization, and PushMirror keep working. The pod needs HTTPS egress to the source, and the operator trusts the source certificate through the system CA bundle only.

## Per repository

Each pass, for every entry in `spec.repositories`:

1. Reads the source's branches, tags, and default branch with Git protocol v2 (`ls-refs`). A source that does not exist, or that the source token cannot read, is reported in `status.failedRepositories`.
2. Creates the destination repository when it is missing, with `spec.visibility` (`Public` by default) and the description `Synced from <source URL>`. A missing organization is created first (`POST /admin/organizations`) with the token's user as its owner. With `createOrganizations: false` or `createRepositories: false`, the missing one is reported instead. An existing repository is used only when it is empty, when `status.repositories` already records it, or with `adoptExistingRepositories: true`, so an unrelated repository with the same name is never overwritten.
3. Compares the source refs with the destination refs (`receive-pack` advertisement). Every branch and tag that differs is force-updated in one push, and the pack streams from the source to GHES without being held in memory or on disk. The destination's refs are sent to the source as already present, so only new objects travel. Nothing is fetched or pushed when every ref matches.
4. Sets the repository's default branch to the source's (`PATCH /repos/:org/:repo`). GHES otherwise picks one from the first push. The matched branch is recorded in `status.repositories[].defaultBranch`, and later passes check GHES again only when the source's default branch changes.

The pass repeats every `spec.resyncIntervalSeconds` (60 to 86400, default 3600). A pass over unchanged repositories makes two requests to the source and two to GHES per repository. A force-moved tag upstream, such as `v4` moving to a new release, is force-moved on GHES by the next pass.

## Visibility

| `visibility` | Repository | Who can use the actions |
| --- | --- | --- |
| `Public` (default) | Public | Every workflow on the instance |
| `Internal` | Internal, with the actions access level set to `enterprise` (`PUT /repos/:org/:repo/actions/permissions/access`) | Workflows in every organization of the enterprise |

`visibility` applies only to repositories the operator creates. An existing repository keeps its visibility and access level.

## The actions organization

GHES ships the `actions` organization with bundled copies of common actions. Syncing `actions/checkout` into it updates the bundled copy, which already has content, so the entry needs `adoptExistingRepositories: true`, and the token's user must own the organization (`ghe-org-admin-promote -u <user> -o actions` on the appliance). A `destination` in another organization leaves the bundled copies alone.

## Status

| Field | Meaning |
| --- | --- |
| `synced` | Repositories that match their source after the last pass |
| `failed` | Repositories the last pass could not copy |
| `repositories` | One entry per repository this resource copies into: source, repository, `refs` (branches and tags on the source), `defaultBranch`, and `lastUpdateTime`, when a pass last pushed a change |
| `failedRepositories` | Repositories the last pass could not copy, by source, with the reason |

| Reason | Ready | Meaning |
| --- | --- | --- |
| `Synced` | True | Every repository matches its source |
| `RepositoriesNotSynced` | False | Some repositories could not be copied, see `status.failedRepositories` |
| `MissingScopes` | False | The GHES token lacks `repo` or `workflow` |
| `GitHubError`, `RateLimited` | False | Retried after one minute, or after the delay GHES returned |

A failure tied to one repository (a missing source, a rejected ref, a GHES `403`, `404`, or `422`) is reported for that repository and does not stop the others. A GHES server error, rate limit, or rejected token stops the pass.

## Conflicts

Two ActionsSync resources that list the same destination would push into one repository. The oldest resource owns it, and the others report it in `status.failedRepositories` with the owner's name and copy their other repositories as usual. Two entries of one resource with the same destination are rejected by CEL, compared case-insensitively.

## Deleting an ActionsSync

Deleting the resource, or dropping an entry from `spec.repositories`, stops the copying. The GHES repositories stay with everything already pushed, and no finalizer is involved.

## Limits

- Branches and tags deleted upstream stay on GHES, as with actions-sync. Pull request refs and other refs outside `refs/heads/` and `refs/tags/` are not copied.
- A branch protected on GHES rejects the force-update, and the repository is reported with GHES's reason.
- One resource lists at most 100 repositories, which keeps the CEL check within the API server cost budget. Split a longer list across resources.
- The source must speak Git protocol v2, which GitHub.com and GHES do.
- GHES's own push limits apply, such as its maximum file and push size. The first copy of a large repository transfers its whole history in one push, and a destination that stays silent for five minutes while indexing fails the pass, which the next pass retries.
- An HTTP proxy or extra CA bundle for the source is not configurable.

## Conclusion

An ActionsSync keeps a list of action repositories on GHES equal to their source, branch for branch and tag for tag, creating organizations and repositories as needed. It never overwrites an unrelated repository, and deleting it leaves the copies in place.
