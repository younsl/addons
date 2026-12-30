# PushMirror

A PushMirror resource migrates GitLab groups into a GHES organization through [GitLab push mirrors](https://docs.gitlab.com/user/project/repository/mirror/push/). Every project in the source, archived ones included, gets a GHES repository with the same name (the project path) and a push mirror into it, so every later push to GitLab reaches GHES. See [push-mirror.yaml](../examples/push-mirror.yaml) and [push-mirror-all-groups.yaml](../examples/push-mirror-all-groups.yaml).

The source is one of two, and cannot change after creation:

| Source | Projects |
| --- | --- |
| `gitlab.group: platform` | The group and every subgroup below it |
| `gitlab.allGroups: true` | Every group the GitLab token can see. Projects in personal namespaces are left out |

```yaml
spec:
  gitlab:
    group: platform
  ghes:
    organization: acme
```

```yaml
spec:
  gitlab:
    allGroups: true
  ghes:
    organization: acme
```

| GitLab project | GHES repository |
| --- | --- |
| `platform/api` | `acme/api` |
| `platform/backend/billing` | `acme/billing` |
| `platform/tools/cli/release` | `acme/release` |

## Setup

PushMirror needs three settings besides the GHES ones. Without them the operator still runs, and every PushMirror reports `NotConfigured`.

| Setting | Chart value | Requirement |
| --- | --- | --- |
| `GITLAB_URL` | `gitlab.url` | GitLab base URL |
| `GITLAB_TOKEN` | `gitlab.existingSecret` | `api` scope, Maintainer role on the mirrored projects. With `allGroups`, an administrator token sees every group |
| `GHES_MIRROR_TOKEN` | `ghes.mirror.existingSecret` | `repo` and `workflow` scopes. GitLab pushes with it, and GHES rejects a push that changes `.github/workflows` without `workflow` |
| `GITLAB_CA_FILE` | `gitlab.caBundle.configMapName` | Optional extra CA bundle |

The GHES token (`GHES_TOKEN`) creates the repositories and grants push access, so it also needs the `repo` scope. The [preflight](preflight.md) checks GitLab first, then both GHES tokens, before any controller starts. A rejected token or a missing scope exits with code 1.

## Per project

Each pass lists the source projects (`GET /groups/:id/projects?include_subgroups=true`, or `GET /projects` filtered to group namespaces) and, for each project:

1. Creates `<organization>/<project path>` when it is missing, with `spec.ghes.visibility` (`Private` by default) and the description `Mirror of <GitLab URL>`. With `createRepositories: false` a missing repository is reported in `status.failedProjects`. An existing repository is used only when it is empty, when `status.mirrors` already records it, or with `ghes.adoptExistingRepositories: true`. Any other existing repository is reported in `status.failedProjects` and left untouched: no push access, no mirror. This keeps an unrelated repository that happens to share the name from being overwritten.
2. Gives the mirror user push access when it has none. When GHES sends an invitation instead, the operator accepts it with the mirror token.
3. Creates the GitLab push mirror to `https://<mirror user>:<mirror token>@<GHES host>/<organization>/<repository>.git` with `enabled`, `onlyProtectedBranches`, and `keepDivergentRefs` from the spec, then forces a first push (`POST /projects/:id/remote_mirrors/:mirror_id/sync`).
4. Once GitLab reports a successful push, sets the repository's default branch to the project's GitLab default branch (`PATCH /repos/:org/:repo`). GHES otherwise picks one from the first push, which often differs. A branch not on GHES yet (`onlyProtectedBranches` with an unprotected default branch, for example) is tried again on the next pass. The matched branch is recorded in `status.mirrors[].defaultBranch`, and later passes check GHES again only when GitLab's default branch changes.
5. With `spec.syncOptions.topics: true`, gives the repository the project's GitLab topics (`PUT /repos/:org/:repo/topics`), which replace any topics set on GHES. Off by default, which leaves GHES topics alone.

GitHub accepts fewer topic names than GitLab, so each topic is converted first:

| GitLab topic | GHES topic |
| --- | --- |
| `Rust` | `rust` |
| `Machine Learning` | `machine-learning` |
| `--edge__case--` | `edge-case` |
| `백엔드` | dropped |

Letters are lowercased, every run of other characters becomes one hyphen, and a name is cut to 50 characters. A topic with no ASCII letter or digit is dropped, and only the first 20 in alphabetical order are kept. The applied topics are recorded in `status.mirrors[].topics`, and later passes call GHES again only when GitLab's topics change. A repository that never received topics keeps its own while its GitLab project has none.

The operator repeats the pass every `spec.resyncIntervalSeconds` (30 to 86400). The CRD defaults it to 300, so the stored spec always shows the interval in use, and `RESYNC_INTERVAL_SECONDS` does not apply to PushMirror. A pass finds new projects, puts changed mirror settings back, and refreshes the status. It reads no Git data, so its interval does not delay any push.

Once a mirror exists, GitLab pushes on its own whenever commits reach the project, within five minutes (one minute with `onlyProtectedBranches`). With `keepDivergentRefs`, a ref that diverged on GHES is skipped and GitLab marks the update failed, which the resource reports as `PushFailed`.

A mirror the operator created is kept on later passes, and only its settings are updated. The repository and push access are checked again only while its last push failed. The [Remote mirrors API](https://docs.gitlab.com/api/remote_mirrors/) always scrubs the credentials from a mirror URL, and its update endpoint takes no URL, so the operator cannot tell which token a mirror carries:

- A mirror into the same repository that this resource did not create (made by hand, or before the operator ran) is replaced on the first pass. Its repository already has content, so this needs `ghes.adoptExistingRepositories: true`.
- `status.credentialFingerprint` holds a SHA-256 prefix of the mirror user and token. When the mirror token changes, every mirror is replaced on the next pass.

## Exclusions and name clashes

`spec.gitlab.exclude` entries are compared case-insensitively. An entry matches:

| Entry | Skips |
| --- | --- |
| `sandbox` | Every project whose path is `sandbox`, and the group `sandbox` with everything below it |
| `platform/legacy/api` | That one project |
| `platform/legacy` | The group `platform/legacy` with everything below it |

- Two projects in different groups with the same path would push to one repository. Both are skipped and reported in `status.failedProjects`. Exclude one of them by its full path to mirror the other.
- A project that leaves the group, or becomes excluded, loses the mirror this resource made. Its repository stays on GHES. Excluding a project is how its migration ends, and the console then shows it as [Migrated](console.md#migration-status).

## Status

| Field | Meaning |
| --- | --- |
| `projects` | Projects found in the source, excluded ones left out. Shown as the `Projects` column |
| `mirrored` | Projects with a push mirror |
| `pushFailed` | Mirrors whose last push failed |
| `mirrors` | One entry per mirror: project, repository, mirror ID, and GitLab's `lastUpdateStatus` (`none`, `scheduled`, `started`, `finished`, `failed`), `lastSuccessfulUpdateAt`, `lastError`, the `defaultBranch` the repository was given, and the `topics` it was given |
| `failedProjects` | Projects the last pass could not mirror, with the reason |

| Reason | Ready | Meaning |
| --- | --- | --- |
| `Synced` | True | Every project has a mirror and no last push failed |
| `PushFailed` | False | Mirrors exist, but GitLab reports a failed push, see `status.mirrors` |
| `ProjectsNotMirrored` | False | Some projects have no mirror, see `status.failedProjects` |
| `GroupNotFound` | False | `spec.gitlab.group` does not exist or the GitLab token cannot see it |
| `InvalidSpec` | False | Neither or both of `group` and `allGroups` are set, which CEL rejects on new resources |
| `NotConfigured` | False | GitLab settings are missing |
| `Conflict` | False | Another PushMirror already mirrors into the same organization |
| `GitLabError`, `GitHubError`, `RateLimited` | False | The pass stopped. Mirrors it already created stay in `status.mirrors`. Retried after one minute, or after the delay the server returned |

One PushMirror owns each GHES organization, since two groups mirrored into one organization could claim the same repository name. The oldest resource wins.

## Deleting a PushMirror

A finalizer deletes every GitLab push mirror listed in `status.mirrors`. Repositories on GHES stay, with everything already pushed. A mirror already gone counts as deleted. Any other error keeps the resource `Terminating` until a retry succeeds. When GitLab is not configured, the mirrors are left in place.

## Limits

- `spec.gitlab.group`, `spec.gitlab.allGroups`, and `spec.ghes.organization` are immutable.
- GitLab allows at most 10 enabled push mirrors per project. A project already at the limit is reported in `status.failedProjects`.
- One pass makes one GitLab request per project, plus GHES requests for new or failing mirrors, one after another. A source of thousands of projects takes minutes per pass.
- A source list longer than 500 pages (50,000 projects) fails the pass instead of mirroring part of it, since projects missing from a partial list would lose their mirrors.
- `status.mirrors` keeps one entry per project, so the resource grows with the source. Split very large instances into several group resources, each into its own organization, before the status nears the 1.5 MiB object limit (several thousand projects).
- `visibility` applies only to repositories the operator creates.
- Branch filtering by regular expression (GitLab Premium) is not supported. `onlyProtectedBranches` is the only filter.
- Whether GitLab runs push mirrors for archived projects depends on the GitLab instance. Their repositories are created either way.

## Conclusion

A PushMirror gives each source project one GHES repository and one GitLab push mirror, and GitLab does the pushing. It never overwrites an unrelated repository, and deleting it removes the mirrors but keeps the repositories.
