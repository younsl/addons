# scripts

Repository maintenance scripts, not part of any released artifact. The ci-* scripts next to them hold release decisions for the workflows and document themselves in their headers.

## clean-build-artifacts.sh

Reclaims disk space by removing Go and Rust build output. Rust `target/` directories dominate this repository: a full local build of all 15 crates reaches roughly 200 GB, since every crate keeps its own independent `target/` with both debug and release profiles.

Dry run is the default. Nothing is deleted without `--yes`.

```bash
./.github/scripts/clean-build-artifacts.sh                     # report sizes and total, delete nothing
./.github/scripts/clean-build-artifacts.sh --yes               # delete
./.github/scripts/clean-build-artifacts.sh --yes --node        # also delete node_modules and dist
./.github/scripts/clean-build-artifacts.sh --yes --local-only  # repository only, keep global caches
```

### What each flag removes

| Scope | Flag | Targets |
| --- | --- | --- |
| Repository | default | Every `target/` whose parent holds a `Cargo.toml`, plus any `.zig-cache` |
| Global | default | `~/Library/Caches/go-build`, `~/.cache/go-build`, `~/.cache/zig`, `GOMODCACHE`, `~/.cargo/registry/{cache,src}`, `~/.cargo/git/checkouts` |
| Repository | `--node` | Every `node_modules` and `dist` under the repository |
| Global | `--local-only` | Suppressed, leaving only the repository paths |

Sources, lockfiles, and `~/go/bin` are never touched.

### Recovery cost

Everything removed is regenerable, but not for free.

- The next build of each Rust crate is a cold rebuild with no incremental cache.
- Cargo re-downloads crate sources and git checkouts from the network.
- Go re-downloads modules on the next `go build`.
- After `--node`, the hyperbilling-mcp and ghes-site-admin-operator (npm) frontends need their packages reinstalled before they build again.

### Notes

A directory named `target` is only matched when a `Cargo.toml` sits next to it, so an unrelated directory of that name is left alone.

The Go module cache is stored read-only at mode 0444, and `rm -rf` fails on it with `Permission denied`. The script calls `go clean -modcache` instead, falling back to `chmod -R u+w` when `go` is not on `PATH`.

The `du` totals are measured before deletion, so the reported figure is what the paths held rather than what the filesystem later reports. On APFS the two differ, because clones and snapshots share blocks.

Both before and after, the script prints `df` for `/System/Volumes/Data`. On macOS, `df /` reports the read-only system volume and always looks nearly full, which is not the number worth watching.

## cargo-changed.sh

Runs `cargo fmt --check`, `cargo clippy -- -D warnings`, or `cargo test` in every crate that owns one of the given files. The repository has no root Cargo workspace, so the script walks up from each file to the nearest `Cargo.toml`.

It is wired into `.pre-commit-config.yaml`: fmt and clippy run on `pre-commit`, test runs on `pre-push`. Install both hook types once with `pre-commit install`.

The script `cd`s into each crate instead of passing `--manifest-path`, because rustup picks `rust-toolchain.toml` from the working directory.

## audit-lockfiles.sh

Fails when an addon or CLI dependency lockfile holds a known vulnerability. It runs `cargo audit` on every `Cargo.lock`, `npm audit` on every `package-lock.json`, and `pnpm audit` on every `pnpm-lock.yaml` under `box/addons` and `box/cli`. Given file arguments, it audits only the lockfiles that own those files.

```bash
./.github/scripts/audit-lockfiles.sh                                                # every addon and CLI
./.github/scripts/audit-lockfiles.sh box/addons/containers/imds-bridge/Cargo.toml   # one component
```

For Rust, a vulnerability always fails, and so does an unsound advisory that a patched release fixes. Unmaintained and yanked notices do not fail, because no update resolves them.

It runs as the `audit-lockfiles` pre-commit hook when a manifest or lockfile changes. No workflow runs it, so an advisory published against an untouched lockfile shows up only on a manual run.

An advisory with no patched release is ignored per component, each entry with a one-line reason.

| Lockfile | Ignore list |
| --- | --- |
| `Cargo.lock` | `.cargo/audit.toml` next to it |
| `package-lock.json` | `.npm-audit-ignore` next to it, one GHSA ID per line |
| `pnpm-lock.yaml` | `auditConfig.ignoreGhsas` in `pnpm-workspace.yaml` |

Requires `cargo-audit`, `jq`, `npm`, and `pnpm` for the lockfile kinds it meets.

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.5](https://www.anthropic.com/claude/opus) (High effort).
