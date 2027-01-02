#!/usr/bin/env bash
# PostToolUse check that a chart template declares one resource. SessionStart only records the baseline.
set -euo pipefail

command -v jq >/dev/null 2>&1 && command -v git >/dev/null 2>&1 || exit 0
payload="$(</dev/stdin)"
field() { jq -r "$1 // empty" <<<"$payload"; }

count() { awk '/^---/ { seen = 0 } /^kind:/ && !seen { n++; seen = 1 } END { print n + 0 }'; }

changed() {
  local specs=('templates/*.yaml' 'templates/*.yml' '*/templates/*.yaml' '*/templates/*.yml')
  git -C "$1" diff --name-only -z HEAD -- "${specs[@]}" 2>/dev/null || git -C "$1" ls-files -z --cached -- "${specs[@]}"
  git -C "$1" ls-files -z --others --exclude-standard -- "${specs[@]}"
}

in_chart() {
  local dir="${1%/templates/*}"
  [[ "$1" == */templates/* && -f "$dir/Chart.yaml" ]]
}

files=()
file="$(field .tool_input.file_path)"
if [[ -n "$file" ]]; then
  files=("$file")
else
  cwd="$(field .cwd)"
  root="$(git -C "${cwd:-.}" rev-parse --show-toplevel 2>/dev/null)" || exit 0
  session="$(field .session_id | tr -cd '[:alnum:]-')"
  stamp="${TMPDIR:-/tmp}/toil-one-resource-${session:-none}-$(cksum <<<"$root" | cut -d' ' -f1)"
  if [[ "$(field .hook_event_name)" == SessionStart ]]; then
    touch "$stamp"
    exit 0
  fi
  while IFS= read -r -d '' path; do
    [[ -f "$root/$path" ]] || continue
    [[ -e "$stamp" && ! "$root/$path" -nt "$stamp" ]] && continue
    files+=("$root/$path")
  done < <(changed "$root")
  touch "$stamp"
fi

bad=""
for file in ${files[@]+"${files[@]}"}; do
  [[ "$file" == *.y*ml && -f "$file" ]] || continue
  in_chart "$file" || continue
  now="$(count <"$file")"
  ((now > 1)) || continue
  before="$({ git -C "$(dirname "$file")" show "HEAD:./$(basename "$file")" 2>/dev/null || true; } | count)"
  ((now > before)) || continue
  bad+="${bad:+, }$file ($now resources)"
done

[[ -n "$bad" ]] || exit 0
jq -n --arg r "One YAML file declares exactly one resource (helm-chart skill). Split now, one file per resource named after its kind, and repeat a shared condition in each file: $bad. Leave verbatim upstream copies and files this session did not write as they are, and say so in the reply." \
  '{decision: "block", reason: $r}'
