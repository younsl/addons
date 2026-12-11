# Changelog

Notable changes to trivy-collector, newest first.

The app and the chart version independently, and each releases when its own version value changes on merge to `main`. Entries are headed by both, since an operator upgrades them together.

Migration steps live in [docs/upgrading.md](docs/upgrading.md), not here. This file says what changed. That one says what you have to do about it.

## app 1.8.4 / chart 0.16.1

### Security

- react-router-dom and react-router 7.18.6 in the web UI: ReDoS in route matching (CVE-2026-139998, GHSA-x8j4-g9rr-8j87), denial of service via unbounded route matching (CVE-2026-139995, GHSA-2rq8-3rm6-2w8f), prototype pollution in the vendored turbo-stream (CVE-2026-139996, GHSA-qhgm-jj2j-75wj), and XSS in the meta refresh redirect (CVE-2026-139994, GHSA-mjj8-rxh9-q8f5).
- serde_json 1.0.157: stack overflow when parsing a Value from untrusted input (RUSTSEC-2026-0650), RawValue from a Map skipping JSON validation (RUSTSEC-2026-0649), and a non-UTF-8 error message from a `bool` map key (RUSTSEC-2026-0659). The image is rebuilt at the same version.

### Changed

- [kube](https://github.com/kube-rs/kube) 5.2.0 and k8s-openapi 0.29.0 (Kubernetes API v1_33). The image is rebuilt at the same version.
- TLS 1.3 handshakes offer the hybrid post-quantum key exchange X25519MLKEM768 first (rustls `prefer-post-quantum`). Peers without it fall back to X25519 with no extra round trip. The image is rebuilt at the same version.
- [kube](https://github.com/kube-rs/kube) 5.3.0 (from 5.2.0). The image is rebuilt at the same version.

## app 1.8.3 / chart 0.16.0

The single image splits into a scraper image and a server image, and alert rules learn to match vulnerabilities.

### Added

- `AlertRule` terms can match vulnerabilities: a `vulnerability` block with `ids`, `severities`, `minScore` (CVSS, inclusive), and `fixAvailable`.
- `matcherTerms` holds terms ORed like `nodeSelectorTerms`. Fields inside a term are ANDed. A CEL rule requires exactly one of `matchers` and `matcherTerms`.
- `excludeNamespaces`, `excludePackages`, and `vulnerability.excludeIds` veto what the rest of a term matches.
- `examples/` holds an `AlertRule` manifest per case, checked by `cargo test`.

### Changed

- Two images replace `ghcr.io/younsl/trivy-collector`: `trivy-collector-scraper` and `trivy-collector-server`, each built from its own binary. The server links no SQLite, and the scraper links no UI, REST API, MCP server, or authentication.
- The codebase is a Cargo workspace of seven crates under `crates/`. See [docs/development.md](docs/development.md).
- Chart values `image.repository` and `image.digest` move to `scraper.image` and `server.image`.
- `--mode` and `MODE` are removed, since each binary knows its role. Each binary rejects the other's flags.
- `AlertRule` readiness runs on a `kube::runtime` controller, so a failed status write is retried instead of waiting for the next edit.
- `export-state` runs from the scraper image.
- `GET /api/v1/config` on the server lists only the server's own settings.
- Chart `scraper.resizePolicy` and `server.resizePolicy` default to resizing CPU in place and restarting the container for memory.
- Chart value descriptions are one line each.

### Security

- url 2.5.9 (RUSTSEC-2026-0592) and cookie 0.18.3 (RUSTSEC-2026-0594), released after the first build of this version, so both images are rebuilt at the same version.
- vergen-gitcl replaces vergen-gix for the build metadata. It reads the commit from the git CLI, so the gix crates and the heapless 0.8.0 they pin leave the lockfile (RUSTSEC-2026-0574 to 0582). The binaries carry the same short SHA and dirty flag.

## app 1.8.2 / chart 0.15.1

### Security

Only the crates with an advisory move, so the lockfile stays close to 1.8.1.

- rustls 0.23.46 (RUSTSEC-2026-0285, 0346, 0348, 0349), rustls-webpki 0.103.17 (RUSTSEC-2026-0382), webpki-root-certs 1.0.12 (RUSTSEC-2026-0383).
- sqlx 0.9.1 with libsqlite3-sys 0.39.1, which bundles SQLite 3.54.1 (RUSTSEC-2026-0459).
- rmcp 3.11.0 for the MCP server (RUSTSEC-2026-0457, 0461, 0462).
- quinn-proto 0.11.19 (RUSTSEC-2026-0338, 0340, 0343, 0523, 0524), quinn-udp 0.5.16 (RUSTSEC-2026-0538), ctutils 0.4.8 (RUSTSEC-2026-0385).
- tokio 1.54.1, rustix 1.1.6, and faster-hex 0.10.1 for their unsound warnings (RUSTSEC-2026-0386, 0486, 0306).
- Frontend dev dependencies updated by `npm audit fix`: vite 8.3.8, source-map-js 1.2.2, zod 4.6.7, and the Scalar API reference bundle 1.78.0. The production dependency audit was already clean. picomatch GHSA-fc5q-39xc-vjpf remains in dev tooling (vite, unplugin) until npm has a release past 4.0.7.

## app 1.8.1 / chart 0.13.1

### Security

- A unit test no longer prints the synthesized hub kubeconfig, which carries the cluster bearer token, to stderr. Flagged by CodeQL `rust/cleartext-logging`. Test code only, the release binary is unchanged.

## app 1.8.0 / chart 0.13.0

Alert rules become Kubernetes objects.

### Added

- `AlertRule` custom resource in the `trivy-collector.security.io` API group (`v1alpha1`, namespaced, plural `alertrules`, short name `tcalert`). One object per rule, so `kubectl get alertrules` shows exactly what the UI writes and a rule can be applied from Git.
- A `status` subresource carrying what the collector observed: `lastFiredAt`, `lastFiredWorkload`, `lastFindingCount`, `matchingWorkloads`, `firedCount`, `observedGeneration`, and `Ready` / `Delivered` conditions. `kubectl get alertrules` prints `READY`, `FIRED`, and `LAST-FIRED`.
- `Ready=False` with reason `InvalidVersionExpr` on a rule the evaluator cannot parse, or `Disabled` on one that is switched off. Such a rule used to be silently inert: listed, apparently enabled, never firing.
- `Ready` is answered by a watch on the rules, not as a side effect of firing, so a correct rule watching a package nobody runs reports `Ready=True` with `firedCount: 0` rather than a blank column, and a new or edited rule is answered within a watch event. Readiness deliberately does not ride the report ingest path: evaluation is suppressed until hydration completes and a report only arrives when Trivy Operator rescans, so a freshly created rule would otherwise stay blank for hours. A newer `metadata.generation` is re-acknowledged even when the verdict is unchanged.
- One-shot import of the `trivy-collector-alerts` ConfigMap on startup. Idempotent, skips names that already exist, stamps the ConfigMap with `trivy-collector.security.io/migrated-at`, and never deletes it.
- `trivy-collector crd` prints the CustomResourceDefinition as JSON for `kubectl apply -f -`. `make crd` renders the same definition into the chart, so the schema is authored once, in Rust.
- Chart values `crds.install`, `crds.keep`, `crds.annotations`, and `crds.additionalLabels`. The CRD ships in `templates/`, not `crds/`, because Helm never upgrades anything in `crds/`.
- MCP tools `list_alert_rules` and `get_alert_rule`, both gated on `alerts:get`. Slack webhook URLs are replaced with `[redacted]` rather than dropped. `list_alert_rules` takes `not_ready_only` to find rules that look active but never fire.
- [docs/alerts.md](docs/alerts.md), with an architecture diagram.

### Changed

- Alert writes are server-side applies with the field manager `trivy-collector`, so create and edit are one call and the UI can edit a rule a GitOps controller still claims fields on.
- The API server validates every rule against the CRD schema before it is stored. Field names, types, and requiredness are no longer checked only in application code.
- Audit fields (`createdBy`, `updatedAt`, `updatedBy`) live on the status subresource. An annotation is part of the spec object, so recording an edit there would read as drift to whatever GitOps controller owns the manifest. `created_at` comes from `metadata.creationTimestamp`, which the API server owns, so it cannot be backdated by replaying an old payload.
- `GET /api/v1/alerts` replaced the `configmap` field with `api_version` and `resource`. `items` is unchanged: the HTTP API stays snake_case while the stored object is camelCase, converted in one place.
- Alert responses carry real OpenAPI schemas (`AlertListResponse`, `AlertTestResponse`, `AlertRule`) instead of an untyped `200`.
- `/api/v1/hub/clusters` endpoints are gated on the `admin` resource: `admin:get` lists, `admin:create` registers and validates, `admin:delete` unregisters. They had no RBAC mapping, so any authenticated user, `role:readonly` included, could register or delete a cluster, and `validate` could make the hub pod request an arbitrary URL.
- An `/api/` request with no `(resource, action)` mapping is denied with `403` instead of passed through, so a new endpoint cannot ship without a permission.
- `GET /api/v1/hydration` is gated on `stats:get`.
- The chart `Role` gained `trivy-collector.security.io` `alertrules` and, as a separate rule, `alertrules/status`.

### Removed

- `POST /api/v1/reports`. The push ingest route was public, so anyone who could reach the server could write or delete reports and trigger alert deliveries. Hub-pull replaced pushing, and nothing in the repository called it.
- The `trivy_collector_reports_received_total` metric, which only counted that route.

### Fixed

- A rule named `test` or `preview` is addressable. The draft actions sat at `POST /api/v1/alerts/test` and `/api/v1/alerts/preview`, and a static path segment beats a `{name}` parameter, so `GET`, `PUT` and `DELETE` on a rule with either name matched the POST-only action route and returned `405`. Both moved to `POST /api/v1/alert-drafts/{preview,test}`, which cannot collide with a rule name.
- The OpenAPI document reports the status codes the alerts, hub, notes, and token endpoints actually return. Previously undocumented `400`, `422`, `500`, `502`, and `503` cases now appear, a `400` the SBOM component suggest endpoint never returns is gone, and `POST /api/v1/auth/tokens` declares the request body it takes.
- The OIDC `/auth/login`, `/auth/callback`, and `/auth/error` routes are documented rather than served but absent from the spec.
- A Slack delivery failure is recorded on the rule as `Delivered=False` with the receiver and error, instead of only a log line.

## app 1.7.0 / chart 0.12.0

The PersistentVolume is gone and the UI is reorganised. See [docs/upgrading.md](docs/upgrading.md) for the export you must run first: API tokens and report notes are unrecoverable.

### Added

- `migration.exportState` pre-upgrade hook Job, which reads the legacy database and writes API tokens to a Secret and report notes to a ConfigMap.
- Per-cluster hydration tracking, surfaced on `GET /api/v1/hydration`, on the scraper's `/readyz`, and as a rebuilding banner in the UI.
- Embedded [Scalar](https://scalar.com/) API reference at `/api-docs`, with the bundle shipped in the image and a CSP that removes its ability to reach Scalar's hosted platform.

### Changed

- The scraper owns SQLite on its own `emptyDir` and serves it to the server pods over an internal API on `:8081`. The server holds no database and no volume, so it scales past one replica.
- Reports are treated as a mirror: a scraper starting empty relists them from the clusters that own the CRs.
- Alert evaluation moved onto the scraper's ingest path. In the previous topology the evaluator sat behind an HTTP route the scraper never called, so alerts did not fire at all. Evaluation stays suppressed until hydration completes.
- Navigation folded from a horizontal header into a sidebar. The search and admin pages became top-level entries.
- Database size comes from the SQLite page pragmas rather than `fs::metadata`, so it reports the committed logical size and not an uncheckpointed WAL segment.

### Removed

- `server.persistence.*`. The release provisions no PVC.
- `server.ingress.*`, replaced by `server.gateway.*` (Gateway API `HTTPRoute`).
- `/swagger-ui`. The OpenAPI document stays at `/api-docs/openapi.json`.
- The API-log table and its admin listing. Requests are structured stdout lines, queried through the cluster's log pipeline.

## app 1.6.0 / chart 0.10.0

### Added

- Embedded MCP server on an opt-in `/mcp` endpoint (Streamable HTTP), so LLM agents such as [kagent](https://kagent.dev/) can query reports under the same auth and RBAC as the API. See [docs/mcp.md](docs/mcp.md).

## Earlier

Releases before 1.6.0 predate this file. The chart's `artifacthub.io/changes` annotation in `charts/trivy-collector/Chart.yaml` carries the per-release notes that were published at the time.
