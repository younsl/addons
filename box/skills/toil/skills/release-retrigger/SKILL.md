---
name: release-retrigger
description: Re-publish a release at the same version, by force-dispatching the release workflow or cycling the git tag, optionally after bumping the Rust toolchain (rust-version / MSRV).
when_to_use: Re-releasing, re-tagging, cycling a release tag, or re-triggering a release pipeline, and any request to bump, upgrade, or update the Rust version, toolchain, or MSRV of a Rust tool even without the words "re-release", e.g. "재릴리즈", "0.1.0으로 재릴리즈", "커밋 푸시후 재릴리즈", "태그 다시 찍고 릴리즈", "rust 버전 1.100.0으로 bump 후 재릴리즈". Not for crate dependency bumps, chart bumps (use helm-bump), post-release mirroring (use release-promote), or shipping a new version (use helm-bump or git-ship).
argument-hint: "<tag, version, or project> [rust-version]"
license: Apache-2.0
compatibility: gh CLI authenticated with push and package access, crane for registry lookups, rustup with the target toolchain for Rust bumps
metadata:
  version: "3.0.0"
  category: action
  related: release-promote helm-bump git-ship done-check
allowed-tools: Bash(git *) Bash(gh *) Bash(crane ls *) Bash(crane digest *) Bash(cargo *) Bash(trivy *) Bash(curl -s -o /dev/null *) Read Edit Grep Glob
user-invocable: true
disable-model-invocation: false
---

# Release Retrigger

## Contents

- [Constraints](#constraints)
- [Path Selection](#path-selection)
- [GHCR Reference](#ghcr-reference)
- [Rust Toolchain Bump](#rust-toolchain-bump)
  - [Target Version](#target-version)
  - [Scope](#scope)
  - [Files](#files)
- [Validation](#validation)

## Constraints

- Same version, always: never change the Dockerfile `org.opencontainers.image.version` label, `Cargo.toml` `version`, or `Chart.yaml` `version` and `appVersion`. A request that also wants a real version bump is a separate task
- Version comes from the user, else the current version file or existing tag; never auto-increment
- The requested version must equal an existing artifact (registry tag or git tag) and the version the release ref builds. Otherwise stop and report, never rebuild a different version
- Tag format and commit format come from the repo `AGENTS.md` (e.g. `<component>/<semver>`, `<chart>/charts/<semver>`). An `AGENTS.md` saying releases are not tag-based means the force path
- Runs end to end without confirmation pauses once invoked. A version mismatch or a barred tag path ends the run with a report, and only a widened Rust bump scope asks first
- Uncommitted changes and unpushed commits ship first via git-ship rules, so the release ref is on a remote branch
- Repo release gates (e.g. addons 70% `cargo llvm-cov` line coverage) pass before dispatch, force re-releases included
- Never force-push branches

## Path Selection

| Release trigger | Re-release path |
|-----------------|-----------------|
| Workflow has a `force` dispatch input | `gh workflow run <wf> -f <input>=<choice> -f force=true`, no deletion |
| Tag push triggers the workflow | Delete local tag, remote tag, GitHub Release, and the GHCR version for that tag, then re-tag `HEAD` and push the tag |

- A plain push does not rebuild: the `detect` job skips a version already published, so the force path needs `force=true`
- Input name and choice value are read from the workflow's `workflow_dispatch` block, the authoritative list, not from any list written here
- The choice value is the release name, not the directory (addons: `kuo` for `kubernetes-upgrade-operator`, mapped in `.github/scripts/ci-rust-projects.json`)
- Dispatch one command per project: a shell loop over `gh workflow run` may be denied where single dispatches pass
- Tag path only where the repo `AGENTS.md` allows deleting registry artifacts, otherwise force path or report
- Cleanup commands are independent and run in parallel with errors suppressed for missing items
- GHCR refuses to delete the last tagged version of a package; never delete the whole package (it resets visibility), switch to the force path or report

Force dispatch in addons:

| Project | Command |
|---------|---------|
| Rust scratch containers | `gh workflow run _release-rust-scratch-containers.yml -f project=<project> -f force=true` |
| `harbor` | `gh workflow run release-harbor-arm64.yml -f force=true` |
| `ij` | `gh workflow run _release-rust-cli.yml -f project=ij -f force=true` |
| `vlt` | no release workflow: bump and commit only |

## GHCR Reference

| Tag | Package | Image tag |
|-----|---------|-----------|
| `myapp/1.0.0` | `myapp` | `1.0.0` |
| `mychart/charts/1.2.0` | `charts%2Fmychart` | `1.2.0` |

Version id lookup: `gh api /user/packages/container/<package>/versions --jq '.[] | select(.metadata.container.tags[] == "<tag>") | .id'`; org-owned packages use `/orgs/<org>/`.

## Rust Toolchain Bump

Applies only when the request names a Rust version. The bump ships first, then the named projects take the force path.

### Target Version

- Must be newer than the current `rust-version`. Equal or older: stop and report with no edits, and offer a plain re-release when only a rebuild is wanted
- Must be a published stable release: `curl -s -o /dev/null -w '%{http_code}' https://static.rust-lang.org/dist/channel-rust-<x.y.z>.toml` returns `200`, else stop and report

### Scope

- Rust crates under `box/addons/` (containers) and `box/cli/` (`ij`, `vlt`). List them with `grep -rn '^rust-version' box --include=Cargo.toml --exclude-dir=target`
- Every crate and toolchain pin shares one version. When the pins are older than the target, the bump is repo-wide: confirm the widened scope with the user before editing, then move every crate and pin in one commit. When the pins already sit at the target, only the lagging crates named in the request move
- Re-release only the projects the user named

### Files

| File | Target | Note |
|------|--------|------|
| `Cargo.toml` | `rust-version = "x.y.z"` | Normalize to full semver even if it was minor-only (`"1.95"` becomes `"1.96.0"`) |
| `README.md` | shields.io Rust badge `rust-x.y.z`, prose like `Rust x.y.z` | prose only if present |
| project `AGENTS.md`, `docs/development.md`, `docs/metrics.md` | toolchain mentions | only if present |
| root `README.md` | `x.y+` link to the release tag | repo-wide bumps |
| `.github/workflows/_release-rust-scratch-containers.yml` | `build-binaries` `toolchain:` | `test` job uses `@stable`, no edit |
| `.github/workflows/release-harbor-arm64.yml` | both `toolchain:` pins | |
| `.github/workflows/ci-forklift.yml` | `env.RUST_VERSION` | |
| `box/addons/forklift/rust-toolchain.toml` | `channel` | |

- `_release-rust-cli.yml` uses `@stable` unpinned: no edit
- CHANGELOG entries, `docs/designs/`, `docs/testing/`, and example strings in code or tests record history: leave them
- New clippy lints on the target toolchain are fixed in the same commit, since the release `test` job runs `cargo clippy -- -D warnings` on stable. These are the only code changes allowed, each named in the commit body
- Commit message: `[repo] chore(deps): bump Rust to x.y.z` when the shared pins move, `[<project>] chore(deps): bump Rust to x.y.z` when only lagging crates move. If the push to `main` is denied, ask the user to run it, then continue

## Validation

- `git ls-remote --tags origin <tag>` points at `HEAD` (tag path)
- The triggered run is found with `gh run list` and its detect log shows the forced rebuild line (addons: `exists on GHCR, forced rebuild`)
- `git diff` changes no version value listed in Constraints
- Report the run URL; follow-up status checks belong to release-promote

After a Rust toolchain bump, also:

- No current-state mention of the old version remains, exact or minor-only: `grep -rnE "<old>\.[0-9]+|[Rr]ust[ -]<old>([^.0-9]|$)|<old> toolchain|<old>\+" box .github README.md --include='*.toml' --include='*.md' --include='*.yml' --exclude=Cargo.lock --exclude=CHANGELOG.md --exclude-dir=target --exclude-dir=node_modules --exclude-dir=designs --exclude-dir=testing --exclude-dir=skills` with `<old>` as the escaped old minor (`1\.99`) returns nothing
- `cargo +<x.y.z> clippy -- -D warnings` passes in every crate whose `rust-version` moved
- `trivy fs --scanners vuln --severity HIGH,CRITICAL --exit-code 1` exits 0 in every project about to be re-released. A finding stops the dispatch and is reported, since its fix is a dependency bump outside this task
- The `cargo-zigbuild` pin in `_release-rust-scratch-containers.yml` stays >= 0.25.1 (rustc 1.101+ aarch64 linker arg)
- `gh run view <id> --json jobs`: `detect` succeeds and spawns `test (<project>, ...)`, confirming the forced rebuild path was taken
