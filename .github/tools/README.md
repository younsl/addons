# repo-tools

Release decisions for the workflows and maintenance commands for this repository. Not part of any released artifact.

```bash
cargo run --manifest-path .github/tools/Cargo.toml -- <command>
```

| Command | Purpose | Caller |
| --- | --- | --- |
| `detect-rust`, `detect-charts`, `detect-containers` | Pick what to release and write the job matrices | Release workflows |
| `cargo-changed <fmt\|clippy\|test> <file>...` | Run a cargo check in every crate that owns one of the files | pre-commit, pre-push |
| `audit [file]...` | Fail on a known vulnerability in a dependency lockfile | pre-commit |
| `clean` | Report or delete build artifacts and caches | Manual |

The workflows install the binary through the [setup-repo-tools](../actions/setup-repo-tools/action.yml) action, which builds it once per source change and caches it.

## Release detection

A push releases every candidate whose version file changed anywhere in the push. A manual run releases the selected one, or every candidate. A version already on GHCR is skipped unless `FORCE` is true.

A failed GHCR lookup, a missing version, and a selection that matches nothing fail the job, so none of them is mistaken for a version to release or to skip.

Rust projects come from [rust-projects.json](rust-projects.json), keyed by Dockerfile path. Every field is optional, and an unknown field is an error.

| Field | Default | Meaning |
| --- | --- | --- |
| `project` | Directory of the Dockerfile | Release and image name |
| `binary` | `project` | Cargo binary to build |
| `frontend_manager` | `none` | `npm` or `pnpm` when the image embeds a frontend |
| `frontend_dir` | `-` | Frontend directory, relative to the Dockerfile |
| `embed_dir` | `-` | Directory the crate embeds assets from |
| `ebpf_dir` | `-` | The aya kernel crate built before the binary |
| `test_frontend` | `false` | Build the frontend before the tests |
| `test_dir` | `.` | Where the checks run, relative to the Dockerfile |

## Audit

Runs `cargo audit`, `npm audit`, and `pnpm audit` on the lockfiles under `box/addons`, `box/cli`, and `.github/tools`. With file arguments, only the lockfiles that own those files are audited.

A Rust vulnerability always fails, and so does any other advisory a patched release fixes. Unmaintained and yanked notices do not fail, because no update resolves them. An audit that produces no report fails.

No workflow runs it, so an advisory published against an untouched lockfile shows up only on a manual run.

An advisory with no patched release is ignored per component, each entry with a one-line reason.

| Lockfile | Ignore list |
| --- | --- |
| `Cargo.lock` | `.cargo/audit.toml` next to it |
| `package-lock.json` | `.npm-audit-ignore` next to it, one GHSA ID per line |
| `pnpm-lock.yaml` | `auditConfig.ignoreGhsas` in `pnpm-workspace.yaml` |

Requires `cargo-audit`, `npm`, and `pnpm` for the lockfile kinds it meets.

## Clean

Dry run is the default. Nothing is deleted without `--yes`.

| Flag | Effect |
| --- | --- |
| `--yes` | Delete instead of only reporting |
| `--node` | Include every `node_modules`, and every `dist` next to a `package.json` |
| `--local-only` | Keep the Go, Zig, and Cargo caches shared with other projects |

A `target` directory counts only next to a `Cargo.toml`. Released CLI binaries under `box/cli/<name>/dist` are never touched. Everything removed is regenerable, at the cost of a cold rebuild and fresh downloads.

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
