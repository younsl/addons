---
name: unfork
description: Delete the authenticated GitHub user's forked repositories that have no open pull request, on GitHub and in their local clones, while keeping every fork an open pull request still depends on and every clone holding work that exists nowhere else, and flag open pull requests already handled upstream.
when_to_use: Cleaning up personal GitHub forks, e.g. "PR 없는 포크 삭제", "포크 레포 정리", "안 쓰는 fork 지워줘", "머지된 PR 포크 정리", "이미 처리된 PR 식별", "clean up my forks", "delete stale forks". Not for deleting a non-fork repository, organization-owned forks, or branches inside a repository (use git-ship), and not for freeing disk space (use disk-cleanup).
argument-hint: "[--keep name ...]"
license: Apache-2.0
compatibility: gh authenticated with the delete_repo scope, git, bash 3.2+
metadata:
  version: "2.0.0"
  category: action
  related: disk-cleanup git-ship
allowed-tools: Bash(*/unfork/scripts/unfork.sh *) Bash(*/unfork/scripts/unfork.sh) Bash(gh auth status*) Bash(gh repo list *) Read Grep
user-invocable: true
disable-model-invocation: false
---

# Unfork

## Output Requirements

- `scripts/unfork.sh` (in this skill's base directory) does the discovery and the deletion. No hand-written `gh repo delete` or `rm -rf` per repository, because the script is what checks every keep condition
- One run of the script deletes every eligible fork. Invoking the skill is the confirmation: no `--dry-run` first and no question before deleting, unless the user asks for a preview. The keep conditions below are the safety net
- A fork the user names to spare is passed with `--keep` in that same run
- Scope is forks owned by the account `gh` is logged in as. Organization-owned forks and non-fork repositories are never candidates, whatever the request says
- A missing `delete_repo` scope is fixed by the user, who runs `gh auth refresh -h github.com -s delete_repo` through the `!` prompt prefix. The flow is interactive and widens the token, so it is not run on their behalf
- The request to "delete forks without open PRs" covers merged and closed pull requests too: once nothing is open, the fork is a candidate

## Keep Conditions

A fork matching any row is kept on GitHub and locally.

| Condition | Why |
|-----------|-----|
| An open pull request by the user has its head branch in the fork | Deleting the fork closes the pull request and loses its branch |
| An open pull request targets the fork itself | Someone is waiting on a review there |
| A local clone or one of its linked worktrees has uncommitted or untracked changes, or the clone has stash entries | Work that exists only on this machine |
| A local clone or worktree has commits not pushed to any remote, detached HEAD included | Same, and the fork is where they would be pushed |
| A local clone or worktree contains the current directory | Removing it breaks the running shell |
| Named with `--keep` | The user said so |

Branches pushed to the fork without a pull request do not keep it. When the user mentions work in progress on a fork, pass it with `--keep` instead of asking.

## Already Handled Pull Requests

An open pull request can outlive its purpose when upstream lands the same change another way. The script prints a `handled` row next to the kept fork for each lead below.

| Evidence in the row | Strength |
|---------------------|----------|
| `merging changes nothing in the base branch` | Conclusive: the base branch already has the whole change |
| `linked issues closed` | Lead: confirm the issue was fixed and not closed as stale or not planned |
| `mentioned by merged PR` | Lead: confirm the merged change replaces this one and is not a prerequisite or a passing reference |
| `conflicts with the base branch` | Lead: often plain drift, so compare the diff with the current base |

- A lead is confirmed by comparing the pull request diff with the current base branch and the evidence links, then classified as handled, partly handled, or still needed
- A handled pull request still keeps its fork. Closing it is a public action on someone else's repository, so it is proposed with the evidence and done only when the user agrees. After that a rerun deletes the fork
- No `handled` row means no evidence was found, not proof that the change is still needed. An equivalent fix merged without a link, issue, or conflict is not detected

## Reference

| Item | Behavior |
|------|----------|
| Local clone discovery | Any git directory up to 4 levels under `--root` (default `~/github`) with a remote of any name pointing at the fork |
| Clone of upstream with the fork as a second remote | Counted as the fork's clone and removed with it |
| Linked worktrees | Removed with their clone, wherever they live on disk, including outside `--root`. A clean worktree never keeps a fork |
| Order | Remote first, then worktrees, then the clone. A failed remote delete leaves every local directory in place |
| `failed remote ... 403` | Token lacks `delete_repo`, or the repository needs admin rights the account does not have |
| Fork missing from the list | Owned by an organization, or its upstream was deleted and GitHub no longer marks it as a fork |
| Pull request opened from the fork by another account | Not detected. Ask when the fork has collaborators |

## Report

- Account the run acted as
- Table of deleted forks with their upstream and the local clone and worktree paths removed, if any
- Kept forks with the reason, pull request links included
- Pull requests confirmed as handled or partly handled, with the evidence link and what remains. Leads that turned out still needed get one line
- `failed` rows with the error line, and the fact that nothing else was retried

## Validation

- A second `--dry-run` shows zero `would-delete` rows
- `gh repo list --fork` no longer lists the deleted forks, and still lists every kept one
- Each removed local path no longer exists, and every kept clone is unchanged
