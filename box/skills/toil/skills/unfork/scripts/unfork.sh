#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: unfork.sh [--dry-run] [--root DIR] [--keep NAME]...

Delete every fork owned by the authenticated gh account that has no open
pull request, on GitHub and in local clones under the root, linked worktrees
included. A fork is kept when an open pull request uses it as head or base,
or when a local clone or worktree holds work that exists nowhere else.
Open pull requests that look already handled upstream are flagged, not closed.

  --dry-run    list what would be deleted, delete nothing
  --root DIR   tree scanned for local clones, 4 levels deep (default: ~/github)
  --keep NAME  fork to leave alone, as name or owner/name (repeatable)

stdout: TSV rows "<action>\t<target>\t<item>\t<note>"
        action: would-delete, deleted, kept, failed, handled
        target: remote, local, pr
stderr: progress and summary
EOF
}

DRY_RUN=0
ROOT="$HOME/github"
KEEP=""

lower() { printf '%s' "$1" | tr '[:upper:]' '[:lower:]'; }

while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) DRY_RUN=1 ;;
    --root)
      ROOT="${2:?--root needs a directory}"
      shift
      ;;
    --keep)
      KEEP="$KEEP$(lower "${2:?--keep needs a repository name}" | sed 's#^.*/##')
"
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      usage >&2
      exit 2
      ;;
  esac
  shift
done

for tool in gh git find awk sed tr sort paste; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "missing required tool: $tool" >&2
    exit 1
  }
done

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

log() { printf '%s\n' "$*" >&2; }
emit() { printf '%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "${4:-}"; }

tilde() {
  case "$1" in
    "$HOME"/*) printf '%s/%s' '~' "${1#"$HOME"/}" ;;
    *) printf '%s' "$1" ;;
  esac
}

slug_of() {
  printf '%s\n' "$1" |
    sed -nE 's#^.*github\.com[:/]+([^/]+)/([^/]+)$#\1/\2#p' |
    sed 's#\.git$##' | tr '[:upper:]' '[:lower:]'
}

linked_worktrees() {
  git -C "$1" worktree list --porcelain 2>/dev/null </dev/null | sed -n 's/^worktree //p' |
    while IFS= read -r wt; do
      [ ! -f "$wt/.git" ] || printf '%s\n' "$wt"
    done
}

tree_blocker() {
  local tree=$1
  case "$PWD/" in
    "$tree"/*)
      echo "is the current directory"
      return 0
      ;;
  esac
  if [ -n "$(git -C "$tree" status --porcelain 2>/dev/null)" ]; then
    echo "uncommitted changes"
  elif [ -n "$(git -C "$tree" log HEAD --branches --not --remotes -n 1 --format=%h 2>/dev/null)" ]; then
    echo "commits not pushed to any remote"
  fi
}

local_blocker() {
  local dir=$1 blocker wt
  blocker=$(tree_blocker "$dir")
  if [ -z "$blocker" ] && [ -n "$(git -C "$dir" stash list 2>/dev/null)" ]; then
    blocker="stash entries"
  fi
  if [ -n "$blocker" ]; then
    echo "$blocker"
    return 0
  fi
  linked_worktrees "$dir" >"$TMP/wt-check"
  while IFS= read -r wt; do
    blocker=$(tree_blocker "$wt")
    if [ -n "$blocker" ]; then
      echo "$blocker in worktree $(tilde "$wt")"
      return 0
    fi
  done <"$TMP/wt-check"
}

LOGIN=$(gh api user --jq .login)
log "account: $LOGIN"

if [ "$DRY_RUN" -eq 0 ]; then
  scopes=$(gh api -i user 2>/dev/null | tr -d '\r' | awk -F': ' 'tolower($1) == "x-oauth-scopes" { print $2 }')
  case "$scopes" in
    "" | *delete_repo*) ;;
    *)
      log "gh token lacks the delete_repo scope. Run: gh auth refresh -h github.com -s delete_repo"
      exit 1
      ;;
  esac
fi

# shellcheck disable=SC2016
gh api graphql --paginate -f query='
query($endCursor: String) {
  viewer {
    repositories(first: 100, after: $endCursor, isFork: true, ownerAffiliations: OWNER) {
      pageInfo { hasNextPage endCursor }
      nodes {
        name
        nameWithOwner
        parent { nameWithOwner }
        pullRequests(states: OPEN) { totalCount }
      }
    }
  }
}' --jq '.data.viewer.repositories.nodes[]
  | [.name, .nameWithOwner, (.parent.nameWithOwner // "-"), .pullRequests.totalCount] | @tsv' \
  >"$TMP/forks"

# shellcheck disable=SC2016
fetch_prs() {
  gh api graphql --paginate -f query='
query($endCursor: String) {
  viewer {
    pullRequests(first: 50, after: $endCursor, states: OPEN) {
      pageInfo { hasNextPage endCursor }
      nodes {
        url
        createdAt
        mergeable
        headRepository { nameWithOwner }
        baseRepository { nameWithOwner }
        potentialMergeCommit {
          tree { oid }
          parents(first: 1) { nodes { tree { oid } } }
        }
        closingIssuesReferences(first: 20) { nodes { url state } }
        timelineItems(last: 50, itemTypes: [CROSS_REFERENCED_EVENT]) {
          nodes {
            ... on CrossReferencedEvent {
              source { ... on PullRequest { url mergedAt repository { nameWithOwner } } }
            }
          }
        }
      }
    }
  }
}' --jq '.data.viewer.pullRequests.nodes[]
  | select(.headRepository != null)
  | . as $pr
  | [
      (.potentialMergeCommit | select(. != null)
        | select(.tree.oid == .parents.nodes[0].tree.oid)
        | "merging changes nothing in the base branch"),
      (.closingIssuesReferences.nodes
        | select(length > 0 and all(.[]; .state == "CLOSED"))
        | "linked issues closed: " + (map(.url) | join(" "))),
      ([.timelineItems.nodes[].source
          | select(.mergedAt != null and .mergedAt > $pr.createdAt
              and .repository.nameWithOwner == $pr.baseRepository.nameWithOwner)
          | .url]
        | unique | select(length > 0)
        | "mentioned by merged PR: " + join(" ")),
      (select(.mergeable == "CONFLICTING") | "conflicts with the base branch")
    ] as $evidence
  | [.headRepository.nameWithOwner, .url, .mergeable, ($evidence | join(", "))] | @tsv' \
    >"$TMP/prs"
}

# GitHub computes mergeability lazily and answers UNKNOWN until it is done.
for delay in 3 6 0; do
  fetch_prs
  unknown=$(awk -F'\t' '$3 == "UNKNOWN"' "$TMP/prs" | wc -l | tr -d ' ')
  [ "$unknown" -gt 0 ] && [ "$delay" -gt 0 ] || break
  sleep "$delay"
done
[ "$unknown" -eq 0 ] || log "merge state unknown for $unknown open PRs, handled check incomplete"

: >"$TMP/clones"
if [ -d "$ROOT" ]; then
  find "$ROOT" -maxdepth 4 -type d -name .git -prune 2>/dev/null |
    while IFS= read -r gitdir; do
      dir=${gitdir%/.git}
      git -C "$dir" remote -v 2>/dev/null </dev/null | awk '{ print $2 }' | sort -u |
        while IFS= read -r url; do
          slug=$(slug_of "$url")
          [ -z "$slug" ] || printf '%s\t%s\n' "$slug" "$dir"
        done
    done | sort -u >"$TMP/clones"
fi

log "forks: $(wc -l <"$TMP/forks" | tr -d ' '), scanning clones under $(tilde "$ROOT")"

n_delete=0
n_kept=0
n_failed=0
n_handled=0

while IFS=$'\t' read -r name nwo parent inbound; do
  key=$(lower "$nwo")
  reason=""
  prs=""

  if printf '%s' "$KEEP" | grep -qxF "$(lower "$name")"; then
    reason="excluded by --keep"
  fi

  if [ -z "$reason" ]; then
    prs=$(awk -F'\t' -v k="$key" 'tolower($1) == k { print $2 }' "$TMP/prs" | paste -sd' ' -)
    [ -z "$prs" ] || reason="open PR from this fork: $prs"
  fi

  if [ -z "$reason" ] && [ "$inbound" -gt 0 ]; then
    reason="$inbound open PR into this fork"
  fi

  awk -F'\t' -v k="$key" '$1 == k { print $2 }' "$TMP/clones" >"$TMP/paths"

  if [ -z "$reason" ]; then
    while IFS= read -r path; do
      blocker=$(local_blocker "$path")
      if [ -n "$blocker" ]; then
        reason="local clone $(tilde "$path") has $blocker"
        break
      fi
    done <"$TMP/paths"
  fi

  if [ -n "$reason" ]; then
    emit kept remote "$nwo" "$reason"
    if [ -n "$prs" ]; then
      awk -F'\t' -v k="$key" 'tolower($1) == k && $4 != ""' "$TMP/prs" >"$TMP/handled"
      while IFS=$'\t' read -r _ url _ evidence; do
        emit handled pr "$url" "$evidence"
        n_handled=$((n_handled + 1))
      done <"$TMP/handled"
    fi
    while IFS= read -r path; do
      emit kept local "$(tilde "$path")" "fork kept"
    done <"$TMP/paths"
    n_kept=$((n_kept + 1))
    continue
  fi

  if [ "$DRY_RUN" -eq 1 ]; then
    emit would-delete remote "$nwo" "fork of $parent"
    while IFS= read -r path; do
      linked_worktrees "$path" >"$TMP/wt"
      while IFS= read -r wt; do
        emit would-delete local "$(tilde "$wt")" "worktree of $(tilde "$path")"
      done <"$TMP/wt"
      emit would-delete local "$(tilde "$path")" "clone of $nwo"
    done <"$TMP/paths"
    n_delete=$((n_delete + 1))
    continue
  fi

  if gh repo delete "$nwo" --yes </dev/null >/dev/null 2>"$TMP/err"; then
    emit deleted remote "$nwo" "fork of $parent"
    n_delete=$((n_delete + 1))
    while IFS= read -r path; do
      linked_worktrees "$path" >"$TMP/wt"
      while IFS= read -r wt; do
        if [ -n "$wt" ] && [ -f "$wt/.git" ] && rm -rf "$wt" 2>/dev/null; then
          emit deleted local "$(tilde "$wt")" "worktree of $(tilde "$path")"
        else
          emit failed local "$(tilde "$wt")" "could not remove worktree"
          n_failed=$((n_failed + 1))
        fi
      done <"$TMP/wt"
      if [ -n "$path" ] && [ -d "$path/.git" ] && rm -rf "$path" 2>/dev/null; then
        emit deleted local "$(tilde "$path")" "clone of $nwo"
      else
        emit failed local "$(tilde "$path")" "could not remove directory"
        n_failed=$((n_failed + 1))
      fi
    done <"$TMP/paths"
  else
    emit failed remote "$nwo" "$(head -n 1 "$TMP/err")"
    while IFS= read -r path; do
      emit kept local "$(tilde "$path")" "remote delete failed"
    done <"$TMP/paths"
    n_failed=$((n_failed + 1))
  fi
done <"$TMP/forks"

if [ "$DRY_RUN" -eq 1 ]; then
  log "dry run: $n_delete forks would be deleted, $n_kept kept"
else
  log "deleted $n_delete forks, kept $n_kept, failed $n_failed"
fi
[ "$n_handled" -eq 0 ] || log "$n_handled open PRs may already be handled upstream"
