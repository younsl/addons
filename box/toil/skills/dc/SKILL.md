---
name: dc
description: Verification gate and evidence-based status report before calling work done, committing, or releasing, covering Rust, Go, Helm, Terraform, Kubernetes YAML, CI workflows, Dockerfiles, docs, and release readiness.
when_to_use: Requests such as "작업 완료인가?", "구현 완료인가?", "남은 작업은?", "릴리즈 준비된건가?", "cargo fmt, cargo clippy 검증", "gofmt, go fix 적용", "다시 확인해줘", and automatically after finishing any implementation. Not for committing or pushing (use git-ship), re-releasing (use release-retrigger), or post-release status (use release-promote).
argument-hint: "[path or version]"
license: Apache-2.0
compatibility: Uses whichever toolchains the change touches (cargo, cargo-llvm-cov, go, helm, helm-docs, kubeconform, terraform, terragrunt, actionlint, glab, hadolint, docker, trivy); missing tools are reported as not run
metadata:
  version: "2.3.0"
  category: validator
  related: git-ship release-retrigger writing-style helm-chart terraform-generator
allowed-tools: Bash(cargo *) Bash(go *) Bash(gofmt *) Bash(make *) Bash(helm *) Bash(helm-docs *) Bash(kubeconform *) Bash(terraform *) Bash(terragrunt *) Bash(actionlint *) Bash(glab ci lint*) Bash(hadolint *) Bash(docker build *) Bash(trivy *) Bash(grep *) Bash(git *) Read Grep Glob
user-invocable: true
disable-model-invocation: false
---

# Done Check

Answer "is it done?" with evidence, not memory of what was attempted.

## Output Requirements

- Gate runs on the files changed in the task (`git diff --name-only` against the merge base plus untracked)
- Repo targets (`Makefile`, `justfile`, CI config) replace the table checks they cover; table checks they do not cover still run
- Every check is reported as passed, failed (with the decisive error line), or not run (with reason); never claim a check that did not run
- Progress and the report are one compact checklist, one line per check in gate order: `[x]` passed, `[!]` failed, `[-]` not run, `[ ]` pending. A line holds the check name plus at most one short clause (fix applied, error line, reason). No tables or prose paragraphs around it, so the state reads at a glance
- A trivy exit 0 counts as passed only when something was scanned. `Not scanned` in the report summary, or an empty `.Results` in `--format json`, is not run whatever the exit code
- Auto-fixers (`cargo fmt`, `gofmt -w`, `go fix`) are applied, not just reported, except in vendored or third-party code
- Report ends with a verdict line: done, or a numbered list of remaining items with owner (Claude or user)

## Gate by Change Type

| Changed | Checks |
|---------|--------|
| Rust | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`; before a release `cargo llvm-cov --fail-under-lines 70` (or the repo `coverage` target), below threshold is failed |
| Go | `gofmt -l` empty, `go fix ./...` repeated until no diff, `go vet ./...`, `go test ./...` |
| Rust, Go, or Node project, any file | `trivy fs --scanners vuln --severity HIGH,CRITICAL --exit-code 1 <project dir>` exits 0, without `--ignore-unfixed` or a `.trivyignore`. One finding is failed, fixable or not. Not run blocks a done verdict |
| Helm chart | One resource per changed template (`grep -c '^kind:'` prints 0 or 1), 2 or more is failed unless an `if`/`else` picks one of the kinds. Then the `helm-chart` skill Validation (`helm lint --strict`, `helm template` per values file piped to `kubeconform -strict`, `helm unittest`, helm-docs) |
| Terraform | `terraform-generator` skill Validation (`terraform fmt -check -recursive` or `terragrunt hcl fmt --check`, `validate`) |
| Kubernetes YAML | `helm-chart` skill Validation (`kubeconform -strict` with CRD schemas; server-side dry-run only where cluster access exists) |
| GitHub Actions workflow | `actionlint` with the repo `.github/actionlint.yaml` declaring the `ubuntu-26.04*` runner labels (github-actions-generator Validation). A missing config is reported, never bypassed with `-ignore` |
| GitLab CI | `glab ci lint` |
| Dockerfile | `hadolint`, `docker build` for the native arch only; the non-native arch is built by CI and reported as not run. `trivy image --severity HIGH,CRITICAL --exit-code 1` on the native build exits 0. A `scratch` image with a static Rust binary lists no packages unless it was built with `cargo auditable`, so that line is not run and the `trivy fs` scan of its lockfile is the evidence. It does not block a done verdict when that scan passed |
| Anything that serves or terminates TLS (app, load balancer, gateway, CDN) | `curl -sSko /dev/null --tlsv1.3 --curves X25519MLKEM768 https://<host>` exits 0 against the running endpoint. Exit 35 means no hybrid key exchange and is failed, exit 4 means the local curl lacks it (macOS `/usr/bin/curl`) and is not run. Non-HTTP ports use `openssl s_client -tls1_3 -groups X25519MLKEM768` from OpenSSL 3.5+. Not run blocks a done verdict |
| Anything that opens TLS connections (operator, agent, CLI, client) | Two proofs. The `ClientHello` of the built artifact lists `X25519MLKEM768` first in `supported_groups` and `key_share`, read from a local listener. A real handshake with every peer it calls reports the negotiated group per peer. A peer that stays classical is reported with its reason (often the load balancer policy in front of it), and is not a failure of the client. An enabled feature flag is not proof. Not run blocks a done verdict |
| Docs / MR text | `writing-style` skill validation greps |

## Release Readiness (for "릴리즈 준비된건가?")

- Scope is everything since the last release (its tag, else the commit that last changed the version string), and the full gate above runs on it
- The vulnerability scan runs on every project in scope even when no dependency changed, since new advisories land without a diff. The report states the CRITICAL and HIGH counts
- Working tree clean and `HEAD` equals its upstream after `git fetch`
- Version strings agree (`Cargo.toml`, `Cargo.lock`, Dockerfile version label, `Chart.yaml` `version`/`appVersion`, `values.yaml` `image.tag`, README badges, Go ldflags or `VERSION`); `helm template` renders the expected image tag
- Target version not already published (git tag, or the registry artifact for repos that release on push without tags) unless this is an intended re-release
- Toolchain-only bump plus re-release runs `cargo clippy -- -D warnings` on the target toolchain and the repo's release gates before commit and dispatch (release-retrigger Validation)

## Report Shape

```
- [x] cargo fmt --check (applied cargo fmt)
- [x] cargo clippy -D warnings
- [!] cargo test: tests::parse_config panicked at src/config.rs:42
- [-] docker build arm64: non-native arch, built by CI
- [x] trivy fs HIGH,CRITICAL: 0 findings

Not done:
1. Fix tests::parse_config (Claude)
```

## Remaining Work Sources

- Uncommitted or unpushed changes, open MR with stale description, failing pipeline on the branch

## Validation

- Verdict matches the check results
- Every gate check appears as exactly one checklist line, and no line is left `[ ]` in the final report
