# AGENTS.md

Claude Code plugin that is also its own marketplace. It holds the conventions, verification gates, and guarded workflows for Site Reliability Engineering (SRE) work, one skill per file type or workflow.

## Layout

- `.claude-plugin/`: `plugin.json` of the plugin `toil` and `marketplace.json` of the marketplace `younsl`
- `skills/<name>/`: skills
- `hooks/`: `guard.sh` PreToolUse guard and `one-resource.sh` PostToolUse check with its SessionStart baseline, wired in `hooks.json`
- `skills/<name>/scripts/`: executables a skill owns, such as `terraform-generator/scripts/tf-safe-apply`
- `scripts/`: `check.sh` (validation), `test-guard.sh` (guard cases), `test-one-resource.sh` (template check cases), `install.sh` (local link), `skill-toc.py` (Contents for long skills), `eval-cases.py` (renders skill evals as `claude plugin eval` cases)

## Rules

- A skill holds only what the model cannot know or must not decide alone: personal or team conventions, site values, guarded scripts, and corrections that recur. General engineering knowledge and working habits get no skill
- Skills are declarative: constraints and validation criteria, not procedures or boilerplate
- Each SKILL.md stays under 500 lines with `name` matching its directory
- Every skill ships `evals/evals.json` with unique ids and names, and `scripts/check.sh` fails when it is missing or malformed.
- A SKILL.md over 100 lines carries a `## Contents` index of its `##` and `###` headings right before the first section. `scripts/skill-toc.py` writes it, and `scripts/check.sh` fails when it is missing or out of sync, so rerun the script after adding, renaming, or removing a heading
- Public repo: no company names, internal hosts, ticket keys, account IDs, private IPs, emails, or people. Examples use `example.com`, `10.0.0.0/16`, `123456789012`
- Prose follows the writing-style skill: no em dash, no semicolons, links on keywords
- A safety rule that must hold even when no skill is loaded goes in `hooks/guard.sh` with allow, ask, and deny cases in `scripts/test-guard.sh`. Guard decisions prefer ask over deny unless a safe alternative exists
- Terraform applies go through `tf-safe-apply` only. Never weaken its delete and replace check or the guard rule that enforces it
- Bump `version` in `.claude-plugin/plugin.json` when skill behavior changes
- `scripts/check.sh` passes before every commit. Commits follow the root AGENTS.md format with the `[toil]` prefix
