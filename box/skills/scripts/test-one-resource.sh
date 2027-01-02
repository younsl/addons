#!/usr/bin/env bash
# Usage: scripts/test-one-resource.sh
set -euo pipefail

hook="$(cd "$(dirname "${BASH_SOURCE[0]}")/../toil/hooks" && pwd)/one-resource.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export TMPDIR="$work/tmp"
repo="$work/repo"
mkdir -p "$TMPDIR" "$repo/chart/templates/sub" "$repo/docs/templates"
git -C "$repo" init -q
touch "$repo/chart/Chart.yaml"
one=$'kind: Role\nrules: []\n'
two="$one"$'---\nkind: RoleBinding\n'
printf '%s' "$two" >"$repo/chart/templates/old.yaml"
git -C "$repo" add .
git -C "$repo" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false commit -qm init
fail=0

run() { jq -n "$@" | bash "$hook" | jq -r '.decision // "none"'; }
expect() {
  local want="$1" name="$2" got="$3"
  [[ "${got:-none}" == "$want" ]] || { printf 'FAIL want=%s got=%s: %s\n' "$want" "${got:-none}" "$name" >&2; fail=1; }
}
# shellcheck disable=SC2016
edit() { run --arg f "$repo/$1" '{tool_name: "Write", tool_input: {file_path: $f}}'; }
# shellcheck disable=SC2016
shell() { run --arg d "$repo" --arg s "$1" '{tool_name: "Bash", cwd: $d, session_id: $s, tool_input: {command: "x"}}'; }
# shellcheck disable=SC2016
start() { jq -n --arg d "$repo" --arg s "$1" '{hook_event_name: "SessionStart", cwd: $d, session_id: $s}' | bash "$hook"; }

expect none 'nothing changed' "$(shell a)"
printf '%s' "$one" >"$repo/chart/templates/role.yaml"
expect none 'one resource' "$(edit chart/templates/role.yaml)"
printf '{{- range .Values.x }}\n---\n%s{{- end }}\n' "$one" >"$repo/chart/templates/range.yaml"
expect none 'a range over one resource' "$(edit chart/templates/range.yaml)"
printf '{{- if .Values.x }}\nkind: Role\n{{- else }}\nkind: ClusterRole\n{{- end }}\n' >"$repo/chart/templates/either.yaml"
expect none 'one resource of either kind' "$(edit chart/templates/either.yaml)"
printf '%s' "$two" >"$repo/docs/templates/example.yaml"
expect none 'outside a chart' "$(edit docs/templates/example.yaml)"
printf '# edited\n' >>"$repo/chart/templates/old.yaml"
expect none 'an old breach that did not grow' "$(edit chart/templates/old.yaml)"
printf -- '---\nkind: Service\n' >>"$repo/chart/templates/old.yaml"
expect block 'an old breach that grew' "$(edit chart/templates/old.yaml)"
git -C "$repo" checkout -q chart/templates/old.yaml
printf '%s' "$two" >"$repo/chart/templates/sub/rbac.yaml"
expect block 'a second resource through Write' "$(edit chart/templates/sub/rbac.yaml)"
expect block 'a second resource through Bash' "$(shell b)"
expect none 'an untouched file is reported once' "$(shell b)"
start c
expect none 'a file left by another session' "$(shell c)"
touch "$repo/chart/templates/sub/rbac.yaml"
expect block 'a file written after the session started' "$(shell c)"
git -C "$repo" add chart/templates/sub/rbac.yaml
expect block 'a file already staged' "$(shell d)"
git -C "$repo" rm -qf chart/templates/sub/rbac.yaml
mkdir "$repo/templates"
touch "$repo/Chart.yaml"
printf '%s' "$two" >"$repo/templates/rbac.yaml"
expect block 'a chart at the repository root' "$(shell e)"

((fail)) && exit 1
echo "one-resource ok"
