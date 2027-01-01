#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: unfork.sh [--dry-run] [--root DIR] [--keep NAME]...
                 [--handled PR_URL EVIDENCE_URL]...

Delete every fork owned by the authenticated gh account that has no open
pull request, on GitHub and in local clones under the root, linked worktrees
included. A fork is kept when an open pull request uses it as head or base,
or when a local clone or worktree holds work that exists nowhere else.
An open pull request whose change already landed upstream is closed first, so
it no longer keeps its fork. Weaker evidence is printed as a lead, not closed.

  --dry-run    list what would be deleted, delete nothing
  --root DIR   tree scanned for local clones, 4 levels deep (default: ~/github)
  --keep NAME  fork to leave alone, as name or owner/name (repeatable)
  --handled PR_URL EVIDENCE_URL
               close this pull request as replaced by the evidence (repeatable)

stdout: TSV rows "<action>\t<target>\t<item>\t<note>"
        action: would-close, closed, would-delete, deleted, kept, failed, lead
        target: remote, local, pr
stderr: progress and summary
EOF
}

DRY_RUN=0
ROOT="$HOME/github"
KEEP=""
HANDLED=""
SCRIPTS=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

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
    --handled)
      if [ $# -lt 3 ]; then
        usage >&2
        exit 2
      fi
      for url in "$2" "$3"; do
        printf '%s\n' "$url" | grep -qE '^https://github\.com/[^/[:space:]]+/[^/[:space:]]+/(pull/[0-9]+|commit/[0-9a-f]+)$' || {
          echo "--handled needs github.com pull request or commit URLs: $url" >&2
          exit 2
        }
      done
      [ "$2" != "$3" ] || {
        echo "--handled evidence is the pull request itself: $2" >&2
        exit 2
      }
      HANDLED="$HANDLED$2	$3
"
      shift 2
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

for tool in gh git find awk sed tr sort paste python3; do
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
        changedFiles
        baseRef { target { oid } }
        headRepository { nameWithOwner }
        baseRepository { nameWithOwner }
        potentialMergeCommit {
          tree { oid }
          parents(first: 1) { nodes { oid tree { oid } } }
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
  | (.changedFiles > 0 and .potentialMergeCommit != null
      and .potentialMergeCommit.tree.oid == .potentialMergeCommit.parents.nodes[0].tree.oid) as $noop
  | ($noop and .baseRef.target.oid == .potentialMergeCommit.parents.nodes[0].oid) as $current
  | [
      (select($noop) | "merging changes nothing in the base branch"),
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
  | [.headRepository.nameWithOwner, .url, .mergeable, $current, ($evidence | join(", "))] | @tsv' \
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

printf '%s' "$HANDLED" >"$TMP/confirmed"
while IFS=$'\t' read -r url evidence; do
  awk -F'\t' -v u="$url" '$2 == u { found = 1 } END { exit !found }' "$TMP/prs" || {
    log "--handled is not an open pull request of $LOGIN: $url"
    exit 1
  }
  case "$evidence" in
    */pull/*)
      [ "$(gh pr view "$evidence" --json state --jq .state </dev/null)" = "MERGED" ] || {
        log "--handled evidence is not merged: $evidence"
        exit 1
      }
      ;;
  esac
done <"$TMP/confirmed"

log "comparing open pull requests with their base branches"
awk -F'\t' 'NR == FNR { fork[tolower($2)] = 1; next } tolower($1) in fork { print $2 }' \
  "$TMP/forks" "$TMP/prs" >"$TMP/urls"
python3 "$SCRIPTS/landed.py" <"$TMP/urls" >"$TMP/landed" ||
  log "comparison with the base branches failed, no pull request is closed on its result"

# Prints why a pull request can be closed: "<evidence url or ->\t<reason>"
replaced_by() {
  awk -F'\t' -v u="$1" '$1 == u { print $2 "\tconfirmed with --handled"; exit }' "$TMP/confirmed" >"$TMP/why"
  [ -s "$TMP/why" ] || awk -F'\t' -v u="$1" '$1 == u && $2 == "landed" { sub(/ .*/, "", $3); print $3 "\t" $4 }' \
    "$TMP/landed" >"$TMP/why"
  [ -s "$TMP/why" ] || awk -F'\t' -v u="$1" '$2 == u && $4 == "true" { print "-\tmerging changes nothing in the base branch" }' \
    "$TMP/prs" >"$TMP/why"
  cat "$TMP/why"
}

close_pr() {
  local url=$1 evidence=$2 body="Closing this because the base branch already covers this change."
  [ "$evidence" = "-" ] || body="Closing this because the base branch already covers this change, see $evidence"
  gh pr close "$url" --comment "$body" </dev/null >/dev/null 2>"$TMP/err"
}

emit_leads() {
  local url=$1 evidence
  evidence=$(awk -F'\t' -v u="$url" '$2 == u { print $5 }' "$TMP/prs")
  [ -z "$evidence" ] || emit lead pr "$url" "$evidence"
  evidence=$(awk -F'\t' -v u="$url" '$1 == u && $2 != "none" { print $2 ": " $4 ($3 == "-" ? "" : ": " $3) }' "$TMP/landed")
  [ -z "$evidence" ] || emit lead pr "$url" "$evidence"
}

log "forks: $(wc -l <"$TMP/forks" | tr -d ' '), scanning clones under $(tilde "$ROOT")"

n_delete=0
n_kept=0
n_failed=0
n_closed=0

while IFS=$'\t' read -r name nwo parent inbound; do
  key=$(lower "$nwo")
  reason=""

  if printf '%s' "$KEEP" | grep -qxF "$(lower "$name")"; then
    reason="excluded by --keep"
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

  awk -F'\t' -v k="$key" 'tolower($1) == k { print $2 }' "$TMP/prs" >"$TMP/fork-prs"
  : >"$TMP/open-prs"
  while IFS= read -r url; do
    why=$(replaced_by "$url")
    if [ -z "$why" ] || [ -n "$reason" ]; then
      printf '%s\n' "$url" >>"$TMP/open-prs"
      continue
    fi
    evidence=${why%%$'\t'*}
    note=${why#*$'\t'}
    [ "$evidence" = "-" ] || note="$note: $evidence"
    if [ "$DRY_RUN" -eq 1 ]; then
      emit would-close pr "$url" "$note"
    elif close_pr "$url" "$evidence"; then
      emit closed pr "$url" "$note"
    else
      emit failed pr "$url" "$(head -n 1 "$TMP/err")"
      n_failed=$((n_failed + 1))
      printf '%s\n' "$url" >>"$TMP/open-prs"
      continue
    fi
    n_closed=$((n_closed + 1))
  done <"$TMP/fork-prs"

  prs=$(paste -sd' ' - <"$TMP/open-prs")
  if [ -n "$prs" ]; then
    reason="${reason:+$reason, }open PR from this fork: $prs"
  fi

  if [ -z "$reason" ] && [ "$inbound" -gt 0 ]; then
    reason="$inbound open PR into this fork"
  fi

  if [ -n "$reason" ]; then
    emit kept remote "$nwo" "$reason"
    while IFS= read -r url; do
      emit_leads "$url"
    done <"$TMP/open-prs"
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
  log "dry run: $n_closed PRs would be closed, $n_delete forks would be deleted, $n_kept kept"
else
  log "closed $n_closed PRs, deleted $n_delete forks, kept $n_kept, failed $n_failed"
fi
