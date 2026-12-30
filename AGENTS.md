# AGENTS.md

Guidance for coding agents working in this repository.

This file records only what the repository cannot tell you by itself: conventions, policies, and traps. Do not re-add directory trees, Makefile target lists, or per-tool feature summaries. Read the code or the tool's own README instead.

## Overview

Monorepo of Kubernetes addons, operators, CLI tools, and runtime container images. Components with an image and a chart live in `box/addons/`, standalone container images in `box/addons/containers/`, standalone Helm charts in `box/addons/charts/`, CLIs in `box/cli/`, Claude Code skills in `box/skills/` (follow its own AGENTS.md). Every component is built in Rust, except the skills in `box/skills` and `jenkins-inbound-agent`, which extends an upstream image and keeps one directory per Jenkins controller version. `hyperbilling-mcp` and `ghes-site-admin-operator` embed a web frontend that the image build compiles first.

Each component does one thing well. Prefer a new small component over extending an existing one past its purpose.

### Public repository

Everything committed here is public, including commit messages and PR attachments. Never commit company names, internal domains, hostnames, IP ranges, account IDs, ARNs, credentials, personal info, ticket keys (Jira issue IDs), internal service names, or screenshots taken against company systems. Use `example.com`, `10.0.0.0/16`, `123456789012`, `${SECRET_NAME}` instead.

The resume in `site/resume/` is the one exception. It names its owner, their contact address, and their employers.

## Git

Commit directly to `main` with a DCO sign-off (`git commit -s`). Do not open a branch for routine work.

Several agent sessions share this working tree and git index, so the index often holds files you did not stage. Never run `git add -A` or `git add .`. Commit with a pathspec (`git commit -s -- box/addons/<component>`) so other sessions' staged files stay out, then check the scope with `git show --name-only HEAD`.

### Commit messages

Format: `[<TOOLNAME>] <type>(<scope>): <detail message>`

- `<TOOLNAME>` is the component directory name. Use `[repo]` for changes that span components.
- Types: `feat`, `fix`, `refactor`, `docs`, `test`, `chore`.
- No `Claude-Session` trailer in commit messages or PR bodies.

Examples: `[ij] refactor(scan): improve multi-region parallel scanning`, `[repo] chore(docs): update AGENTS.md`.

## Writing

Applies to READMEs, docs, this file, commit messages, and chart annotations.

- Concise English.
- No em dash (`—`), middle dot (`·`), or semicolon. Use a period, comma, colon, or parentheses. Code and command snippets are exempt.
- One physical line per paragraph or list item. Hard wraps turn a one-word edit into a multi-line diff.
- README prose paragraphs (announcements, introductions) prefer plain text over inline code. Fenced command blocks and tables are fine.
- The docs site shows only the current version. Mark a feature added after the first release with `> Available since app version x.y.z.` right under its heading.

### Doc assets

- Every component keeps its documentation assets (diagrams, screenshots, logos) under `<component>/docs/assets/`, optionally in topic subdirectories. Never next to the Markdown that embeds them, and never in a nested `assets/` such as `docs/designs/assets/`.
- Markdown references them by relative path (`docs/assets/architecture.svg` from the README, `../assets/architecture.svg` from `docs/designs/`).
- Files a build or runtime ships (frontend `src/assets`, UI extension bundles such as `argocd-canary-gate/assets/`) are not doc assets and stay where the build expects them.

## Rust

There is no repository-wide workspace. A component is one standalone crate, or one [Cargo workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html) when it ships several crates released together (`node-configuration-operator`, `ghes-site-admin-operator`). Such a workspace keeps its crates under `crates/` and the package fields, dependency versions, lints, and profile below in its root `Cargo.toml`. Match these when adding or touching a crate.

### Crate

- `edition = "2024"` in every crate, new ones included.
- `rust-version` equals the repository toolchain (`1.101.0`). Bump it in every crate together.
- `[lints.rust] unsafe_code = "forbid"` and `[lints.clippy]` with `all`, `pedantic`, and `nursery` at `warn`. A lint that fires across the crate is allowed in `Cargo.toml` with a one-line reason, which requires the groups as `{ level = "warn", priority = -1 }` or clippy fails on `lint_groups_priority`. A single site uses an item-level `#[allow]`.
- `[profile.release]` sets `lto = true`, `codegen-units = 1`, `strip = true`, and `panic = "abort"` for long-running services. `opt-level = "z"` for small I/O-bound services, `3` otherwise.
- Only the tokio features the crate uses, never `full`.
- 2018+ module style: `foo.rs` alongside a `foo/` directory, never `foo/mod.rs`.

### Runtime

- Kubernetes operators and controllers use [kube.rs](https://github.com/kube-rs/kube): `kube::runtime::Controller` for reconcile loops and `#[derive(CustomResource)]` for CRDs. No other client library, no shelling out to `kubectl`.
- CRD specs are validated in the schema and `x-kubernetes-validations` (CEL) through `KubeSchema`, never an admission webhook. A rule CEL cannot express (one spanning several objects) surfaces as a status condition instead of a rejection, and the controller re-runs every check for specs stored before a CRD upgrade.
- TLS is rustls only. Never pull in openssl or native-tls, which breaks the static `scratch` build. Set `default-features = false` on `reqwest` and `kube` and enable the rustls features explicitly.
- Install the `aws-lc-rs` crypto provider once at the top of `main` so every rustls client and listener shares it.
- Errors: `thiserror` enums inside modules, `anyhow` only at the binary boundary (`main` and CLI glue).
- Configuration comes from `clap` derive with an `env` fallback on every flag, so Helm sets values through environment variables.
- Logging uses `tracing` with JSON output by default. Expose `--log-level`/`LOG_LEVEL` and `--log-format`/`LOG_FORMAT` (`json` or `text`), and let `RUST_LOG` override the level through `EnvFilter`.
- Long-running services serve `/healthz`, `/readyz`, and `/metrics` and shut down gracefully on SIGTERM. Use `prometheus-client` for new metrics code.
- A service that publishes an OpenAPI document (utoipa) registers every endpoint in it: `#[utoipa::path]` on the handler and an entry in `ApiDoc`. An endpoint missing from the document is unfinished.

### Verification

- `cargo fmt --check`, `cargo clippy -- -D warnings`, and `cargo test` pass after every change. The pre-commit hook runs them for changed crates. Run `cargo fmt` after the last edit, tests included.
- Unit tests in a `#[cfg(test)]` module in the same file. Integration tests in `tests/`.
- Every addon and CLI lockfile passes `.github/scripts/audit-lockfiles.sh` (cargo audit, npm audit, pnpm audit). An advisory with a patched release is fixed by updating the dependency, never ignored. One without a patch is ignored in the component's own file (`.cargo/audit.toml`, `.npm-audit-ignore`, `auditConfig` in `pnpm-workspace.yaml`) with a one-line reason, and the entry is removed once a patch ships.
- The Rust release workflows (scratch containers and CLI) gate on `trivy fs --scanners vuln --severity CRITICAL,HIGH --exit-code 1` over the component directory, force re-releases included. Zero CRITICAL and zero HIGH findings across its Cargo, npm, and pnpm lockfiles, or nothing is built. No exception: no `.trivyignore`, no `--ignore-unfixed`. A finding without a patched release means replacing or dropping the dependency, else the release stays blocked.
- Every Rust application under `box/` holds at least 70% line coverage, measured with `cargo llvm-cov`. The release workflows gate on it, so check before any release, force re-releases included.

### CodeQL

CodeQL scans test code too and reports it as a real alert.

- Every axum handler argument counts as user input, `State` included. A file path read from config and reached through a handler is flagged `rust/path-injection`. Remove the file system access from the request path. String checks such as filtering `..` are not barriers.
- Printing a value that holds a credential is flagged `rust/cleartext-logging`, even inside a `#[cfg(test)]` module. Assert on it instead of printing it.

### Build

- Container images are `scratch` with statically linked binaries built via cargo-zigbuild. The working cross-compilation setup (toolchain, linker, pinned zig version) lives in `.github/workflows/_release-rust-scratch-containers.yml`.
- zig stays pinned at 0.15.2. From 0.16.0 its bundled musl uses zig's own `malloc`, which never returns freed small blocks to the OS, so long-running services grow until OOMKill. Bump it only after a rebuilt addon holds a flat RSS for 24 hours.
- The root `.gitignore` ignores every path named `config` (AWS credentials). Only `**/src/config` and `**/internal/config` are whitelisted. A `config/` directory anywhere else needs its own exception, or its files silently stay untracked and CI fails on a missing module.

## Helm Charts

- Every chart ships a `values.schema.json` (draft-07), updated in the same commit as `values.yaml`, so misspelled keys and wrong types fail `helm lint` and `helm template` instead of being silently ignored.
- Root and chart-owned blocks set `additionalProperties: false` and the root allows `global`. App config blocks mirror the Rust config structs. Kubernetes pass-through fields (`resources`, `affinity`, `securityContext`, ...) are type-only.
- Every key in `values.yaml` carries a helm-docs comment in the form `# -- (type) description`. Commented-out examples stay plain `#`.
- Reference blocks in templates and examples (`parentRefs`, `backendRefs`, and similar) set every identifying field (`group`, `kind`, `name`, `namespace`). Relying on spec defaults hides the target, and a missing `namespace` points at the wrong one.
- Charts are distributed only as OCI artifacts. Discover versions with [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md) (`crane ls ghcr.io/younsl/charts/{chart}`). `helm search repo` does not work.

## Web UI

Embedded frontends (`hyperbilling-mcp`, `ghes-site-admin-operator`) never use browser-native `alert()`, `confirm()`, `prompt()`, or `title` tooltips. Native dialogs and tooltips cannot be styled, look different in every browser, and break the app's look and feel. `alert()`, `confirm()`, and `prompt()` also block the page until dismissed. Use the app's own modal and tooltip components.

## Releases

Every release triggers on push to `main` when a version value inside a file changes, and skips if that version was already published. No release is tag-based.

| Artifact | Bump this | Effect |
| --- | --- | --- |
| Container image | `org.opencontainers.image.version` label in the Dockerfile | Builds and pushes to GHCR |
| Helm chart | `version` in `Chart.yaml` | Pushes to `ghcr.io/younsl/charts/{chart}` |
| Rust CLI (`ij`) | `version` in `Cargo.toml` | Builds binaries and commits them to `box/cli/ij/dist/x.y.z/` on `main` |

- Release decisions (what changed, what is already published) live in `.github/scripts/ci-*.sh`. Workflows only wire environment and matrices into them. Rust scratch-container projects are listed in `.github/scripts/ci-rust-projects.json`.
- The `paths:` list at the top of each workflow in `.github/workflows/` decides which workflow owns a component. Trust it over any list written elsewhere.
- Editing a Dockerfile without touching its version label runs the workflow and then no-ops. This is the intended way to make non-releasing changes.
- A re-release keeps the same version: fix, push, and dispatch the workflow with `force=true`, which overwrites the tag. Bump a version only when asked.
- Never delete the registry artifact to make room for a rebuild. ghcr refuses to delete the last tagged version of a package, and deleting the whole package drops `latest` and resets the visibility that downstream proxy caches pull through.

## Generated Files

Never edit these by hand. A pre-commit hook regenerates them.

| File | Source | Regenerate |
| --- | --- | --- |
| Chart `README.md` | helm-docs with `box/addons/charts/README.md.gotmpl` or a chart-local `README.md.gotmpl` | `make -C box/addons/charts docs` |
