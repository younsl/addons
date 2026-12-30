#!/usr/bin/env bash
# Usage: scripts/install.sh
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target="$HOME/.claude/skills/toil"

mkdir -p "$(dirname "$target")"
if [[ -e "$target" && ! -L "$target" ]]; then
  echo "error: $target exists and is not a symlink, move it first" >&2
  exit 1
fi
ln -sfn "$root/toil" "$target"
echo "[link] $target -> $root/toil"
echo "Run /reload-plugins in Claude Code to load toil@skills-dir."
