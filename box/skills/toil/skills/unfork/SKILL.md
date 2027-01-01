---
name: unfork
description: Delete the authenticated GitHub user's forked repositories that have no open pull request, on GitHub and in their local clones, after closing the user's open pull requests whose change already landed upstream separately, while keeping every fork an open pull request still depends on and every clone holding work that exists nowhere else.
when_to_use: Cleaning up personal GitHub forks, e.g. "PR 없는 포크 삭제", "포크 레포 정리", "안 쓰는 fork 지워줘", "머지된 PR 포크 정리", "이미 처리된 PR 식별", "따로 머지된 PR 닫고 포크 정리", "clean up my forks", "delete stale forks". Not for deleting a non-fork repository, organization-owned forks, or branches inside a repository (use git-ship), and not for freeing disk space (use disk-cleanup).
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

- `scripts/unfork.sh` (in this skill's base directory) does the discovery, the pull request closing and the deletion. No hand-written `gh pr close`, `gh repo delete` or `rm -rf`, because the script is what checks every keep condition
- The first run closes every pull request proven to have landed upstream and deletes every eligible fork. Each `lead` row it prints is then confirmed or dismissed, and a second run with `--handled` covers the confirmed ones. Invoking the skill is the confirmation: no `--dry-run` first and no question before closing or deleting, unless the user asks for a preview. The keep conditions below are the safety net
- A fork the user names to spare is passed with `--keep` in that same run
- Scope is forks owned by the account `gh` is logged in as. Organization-owned forks and non-fork repositories are never candidates, whatever the request says
- A missing `delete_repo` scope is fixed by the user, who runs `gh auth refresh -h github.com -s delete_repo` through the `!` prompt prefix. The flow is interactive and widens the token, so it is not run on their behalf
- The request to "delete forks without open PRs" covers merged and closed pull requests too: once nothing is open, the fork is a candidate

## Keep Conditions

A fork matching any row is kept on GitHub and locally.

| Condition | Why |
|-----------|-----|
| An open pull request by the user has its head branch in the fork, and its change has not landed upstream | Deleting the fork closes the pull request and loses its branch |
| An open pull request targets the fork itself | Someone is waiting on a review there |
| A local clone or one of its linked worktrees has uncommitted or untracked changes, or the clone has stash entries | Work that exists only on this machine |
| A local clone or worktree has commits not pushed to any remote, detached HEAD included | Same, and the fork is where they would be pushed |
| A local clone or worktree contains the current directory | Removing it breaks the running shell |
| Named with `--keep` | The user said so |

Branches pushed to the fork without a pull request do not keep it. When the user mentions work in progress on a fork, pass it with `--keep` instead of asking.

## Already Handled Pull Requests

An open pull request can outlive its purpose when upstream lands the same change another way. Such a pull request is closed with a one-line comment linking the evidence, and then its fork is deleted in the same run.

| Evidence | Handling |
|----------|----------|
| `landed`: every hunk is in the current base branch and its old form is gone | Closed by the script |
| `merging changes nothing in the base branch`, computed against the current base commit | Closed by the script |
| `partial`, `candidate`, `touched`: part of the diff, the same lines, or only the same files were changed by later commits | Lead |
| `linked issues closed`, `mentioned by merged PR`, `conflicts with the base branch` | Lead |
| `unchecked`: the comparison could not be completed | Lead |

- Every lead is checked by reading the pull request diff against the code now in the base branch and the linked commits. A fix written differently shares no text, so what counts is whether the problem the pull request describes is gone
- A lead counts as handled only when one merged pull request or commit covers the whole behavior change. Leftover version bumps, changelog lines, and tests do not keep it open. A closed issue, a conflict, or a passing mention alone is never enough
- Handled leads are passed as `--handled <pull request url> <merged pull request or commit url>` to the second run, without a question. Partly handled, still needed, and uncertain ones stay open
- Without a `lead` row, a quick search of merged upstream pull requests for the same topic covers a fix made in other files
- A pull request is left open when its fork is named with `--keep` or a local clone holds unpublished work
- A closed pull request cannot be reopened once its fork is deleted, so doubt means it stays open

## Reference

| Item | Behavior |
|------|----------|
| `scripts/landed.py` | Called by `unfork.sh`, read only. Compares hunks with the base branch and lists later commits on the same files |
| Several open pull requests in one fork | Each is judged alone. The fork goes only when none stays open |
| `failed pr` | The close was refused, for example on a locked conversation. The fork is kept |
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
- Closed pull requests with the evidence link and why it covers the change
- Kept forks with the reason, pull request links included
- Partly handled pull requests with the evidence link and what remains. Leads that turned out still needed get one line
- `failed` rows with the error line, and the fact that nothing else was retried

## Validation

- A second `--dry-run` shows zero `would-close` and `would-delete` rows
- `gh repo list --fork` no longer lists the deleted forks, and still lists every kept one
- Each closed pull request shows as `CLOSED` in `gh pr view`
- Each removed local path no longer exists, and every kept clone is unchanged
