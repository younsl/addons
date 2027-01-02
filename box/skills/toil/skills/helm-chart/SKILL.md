---
name: helm-chart
description: Author, extend, and review Helm charts, wrapper-chart values, and Kubernetes manifests or CRD resources (Karpenter, External Secrets, Gateway API, Istio, admission policies) following the user's chart conventions and field rules.
when_to_use: Before editing any chart `values*.yaml`, any file under a chart's `templates/`, `values.schema.json`, or any Kubernetes manifest YAML, inside or outside a chart, even for a small change, and when reviewing them, e.g. "차트에서 HTTPRoute 지원해줘", "values 수정", "리소스 리밋 조정", "새 환경에 차트 추가", "차트 검증", "매니페스트 작성", "NodePool 추가", "ExternalSecret 생성", "ArgoCD diff 해소", "VAP 정책 작성", "kyverno 정책 작성". Not for chart or image version bumps and upstream values sync (use helm-bump), PromQL expressions (use promql-generator), Falco rule content (use falco-rules), AWS resources (use terraform-generator), or commit, push, and MR (use git-ship).
argument-hint: "[chart path, manifest path, or resource kind]"
license: Apache-2.0
compatibility: helm, kubeconform, helm-docs; helm-unittest when the chart has tests; kubectl for server-side dry-run
metadata:
  version: "3.2.0"
  category: generator
  related: helm-bump promql-generator terraform-generator dc
allowed-tools: Bash(helm *) Bash(helm-docs *) Bash(kubeconform *) Bash(kubectl apply --dry-run=server *) Bash(kubectl get *) Bash(kubectl api-resources *) Bash(jq *) Bash(yq *) Bash(diff *) Bash(git diff *) Read Write Edit Grep Glob
user-invocable: true
disable-model-invocation: false
---

# Helm Charts And Kubernetes Manifests

Standard chart and production practice (pinned tags, non-root `securityContext`, probes, `app.kubernetes.io/*` labels, PDB, HA replicas) applies without restating it. Comments follow the global Code Comments rule. Below are the user's conventions. No chart named: infer from cwd or the diff, else ask.

The chart sections cover chart files. Workloads through Operations cover every manifest, rendered or raw. In wrapper chart values they guide the overrides only and never rewrite upstream defaults.

## Contents

- [values.yaml](#valuesyaml)
- [Wrapper Charts](#wrapper-charts)
- [values.schema.json](#valuesschemajson)
- [templates/](#templates)
- [Workloads](#workloads)
- [Services And Traffic](#services-and-traffic)
- [Metrics Scraping](#metrics-scraping)
- [CRDs With Server-Side Defaults](#crds-with-server-side-defaults)
- [Karpenter](#karpenter)
- [Secrets And Policies](#secrets-and-policies)
- [Operations](#operations)
- [Review Output](#review-output)
- [Validation](#validation)

## values.yaml

- Every leaf key has a helm-docs annotation on the line above: `# -- (type) one short line`, no semicolon, even where neighbors use one. Never inline after the value, never multi-line. Parent maps follow the chart
- Every key a template reads is declared in values.yaml, even when empty, because [Helm best practices](https://helm.sh/docs/chart_best_practices/values/#document-valuesyaml) treat the file as the documentation of the chart. A `default` in the template never stands in for a missing key
- Empty defaults carry the real type: `[]` for lists (`tolerations`, `extraContainers`, `relabelings`), `{}` for maps
- Application config YAML outside charts (per-environment `config_<env>.yaml` and similar) uses the same `# -- (type)` annotation above each key
- Comments beyond the annotation follow the global Code Comments rule
- New knobs are a last resort: derive safety features (PDB, leader election) from existing values such as `replicaCount` or an enable flag
- Do not add a `resources` key to components that lack one; absence means "follow upstream defaults"
- Block sequences indented two spaces under their key; RBAC `apiGroups`, `resources`, `verbs` as `-` lines, never flow arrays
- First-party charts expose `imagePullSecrets`, `serviceAccount.name`, and a `resizePolicy` value that defaults to empty

## Wrapper Charts

- values.yaml under the dependency key is the full `helm show values` output of the pinned version, comments intact, with only overrides changed; never a trimmed subset
- Same rule for each alias of the same dependency and for each new environment: copy the existing environment's file and change only environment values
- Unsets use explicit `null` (rule owned by helm-bump)
- Disabling a feature keeps the upstream default block with `enabled: false`, not a collapsed one-liner
- `Chart.yaml` `deprecated: true` only when the whole addon is being removed; per-environment shutdown is `enabled: false`
- Respect upstream internal-default blocks (e.g. Istio `_internal_defaults_do_not_set`): override at the top level, never inside

## values.schema.json

- Every first-party chart ships one: draft-07, hand-written, shared shapes under `definitions`. Wrapper charts rely on the upstream schema
- Helm checks the final merged `.Values` on install, upgrade, lint, and template, and a parent chart cannot bypass a subchart schema ([Schema Files](https://helm.sh/docs/topics/charts/#schema-files)). `--skip-schema-validation` is never the fix for a failing values file
- Strict where the chart owns the shape: root keys, app `config`, user-defined maps (`propertyNames` pattern + `additionalProperties: false`)
- Open for Kubernetes pass-through fields (`resources`, `affinity`, `tolerations`, `securityContext`, probes, `dnsConfig`): `type` only, never re-declare Kubernetes schemas
- Subchart keys and `global` declared at the root as open `object`, subchart internals left to the subchart schema
- Fields users unset with `null` allow it, e.g. `["object", "null"]`
- A key the templates accept in more than one type lists each one, e.g. `["string", "object"]` for a `config` that is either raw text or a map
- A published chart without a schema gets it in two releases: type checks first, then `additionalProperties: false`, with a release note, since misspelled keys that were silently ignored start to fail
- An upstream chart without a schema gets an issue first, with one misspelled key and one wrong type that `helm lint --strict` accepts as the reproduction
- A new values key and its schema entry land in the same change
- A feature or schema addition warrants a minor chart `version` bump: report it, bump only when asked. Render consumer override files first, since stale keys now fail
- No generator plugin (helm-values-schema-json): it over-constrains pass-through fields

## templates/

- One YAML file declares exactly one resource. Never declare a second one after `---`, not even a small companion (ServiceAccount with its RBAC, Role with RoleBinding, Service with ServiceMonitor) or a second object of the same kind. This holds while writing, not only in review: list the resources first, then create one file for each. The toil `one-resource.sh` hook reports a file that gained a second resource, through Write, Edit, or Bash alike, and it is split before any other work
- A `range` that renders one declared resource per list item is fine, `---` separator inside the loop included. The rule counts resources declared in the source, not objects rendered
- File name is the lowercase kind (`clusterrolebinding.yaml`), plus a `-<component>` suffix when the kind repeats, unless the chart's siblings follow another pattern. A condition shared by split files is repeated in each file

| Bad | Good |
|-----|------|
| `rbac.yaml` with ServiceAccount, `---`, ClusterRole, `---`, ClusterRoleBinding | `serviceaccount.yaml`, `clusterrole.yaml`, `clusterrolebinding.yaml` |
| `service.yaml` with Service, `---`, ServiceMonitor | `service.yaml`, `servicemonitor.yaml` |
| `configmap.yaml` with two ConfigMaps split by `---` | `configmap.yaml`, `configmap-dashboards.yaml` |

- A variant of an existing resource (a second Agent, Deployment, or ModelConfig) gets its own file, e.g. `agent.yaml` and `agent-qwen.yaml`, each with its own toggle. A body they share moves to a `define` in `_<name>.tpl`, and the existing resource renders byte-identical after the move
- An existing file that declares several resources is no precedent for a new one. Report it, split it only when asked, and prove the split with an unchanged `helm template` object set
- No `#` comments in templates; Go template comments only when unavoidable
- Conditional values as multi-line `if`/`else` blocks wrapping the key, not inline ternaries
- Optional features follow the existing toggle idiom of the chart (e.g. `{{- if .Values.x.enabled }}`). CRD kinds also check `.Capabilities.APIVersions.Has "<group/version/Kind>"`
- Reference blocks render every identifying field from the CRDs With Server-Side Defaults table unconditionally, never behind `if`, even where existing chart templates do
- Charts expose HTTP traffic through an `HTTPRoute` template, never an `Ingress` template. A chart that still ships `Ingress` gets `HTTPRoute` added and `Ingress` removed in the same change
- Metrics follow the Metrics Scraping rules: a `metrics` container and Service port separate from `http`, and a `ServiceMonitor` template gated on the metrics toggle and the `monitoring.coreos.com/v1/ServiceMonitor` capability, off by default

## Workloads

- Memory limit set, CPU limit omitted (CFS throttling); CPU request only
- CPU request sized from baseline usage under normal load, never from history recorded under a CPU limit (throttling distorts it). Memory limit equals memory request
- Without a CPU limit, pin the runtime CPU count to the request: `GOMAXPROCS` (Go), `-XX:ActiveProcessorCount` (JVM), `DOTNET_PROCESSOR_COUNT` (.NET). Otherwise thread pools size to every node core
- A namespace LimitRange default or ResourceQuota on `limits.cpu` must not inject or require a CPU limit
- CPU limit only for exclusive cores (static CPU manager, Guaranteed pod with integer CPU) or platforms that force requests equal to limits
- Omit fields a controller owns: `spec.replicas` under HPA, KEDA, or Rollouts; resources under VPA. Otherwise add ArgoCD `ignoreDifferences`
- `nodeAffinity.matchExpressions` and Karpenter NodePool `requirements` order: `kubernetes.io/os`, `kubernetes.io/arch`, worker selector (node kind label, `karpenter.sh/nodepool`), then zone or others; a worker label requested for a NodePool goes in both `template.metadata.labels` and `requirements`
- Clusters mix amd64 and arm64 nodes; images must be multi-arch or the arch constraint explicit
- `kubernetes.io/arch` moves to arm64 only when the deployed base tag's index lists arm64. A tag absent from the registry (placeholder or `latest`) leaves the value unchanged
- `resizePolicy` right after `resources`: cpu `NotRequired`, memory `RestartContainer`
- `preStop` sleep with matching `terminationGracePeriodSeconds`; `automountServiceAccountToken: false` unless the API is called; `dnsConfig.options.ndots: "2"` after testing
- Under `ndots: "2"`, in-cluster names are `svc`, `svc.ns`, or the full `svc.ns.svc.cluster.local`, never `svc.ns.svc` (tried as absolute first and fails once). StatefulSet pod names such as `web-0.nginx.ns` use the full domain. Hot external names with one dot get a trailing dot (`example.com.`)

## Services And Traffic

- HTTP routing uses Gateway API `HTTPRoute` (`GRPCRoute` for gRPC) attached to the shared Gateway, never `Ingress`. Existing `Ingress` objects are migrated to `HTTPRoute`, not extended
- Services set `trafficDistribution: PreferSameZone`, never the deprecated `PreferClose` alias. Backends spread across every zone with `topologySpreadConstraints` on `topology.kubernetes.io/zone`, and replicas (HPA `minReplicas` included) stay at or above the zone count, otherwise one zone falls back to cross-zone
- Skip `PreferSameZone` when clients concentrate in one zone (no capacity spillover, that zone overloads) or when `internalTrafficPolicy: Local` already applies
- A gateway that terminates TLS offers `X25519MLKEM768`, proven by the dc handshake on the running gateway, because the default group list depends on the proxy version. A hand-written `ecdhCurves` list without the hybrid turns it off
- Istio `COMPLIANCE_POLICY: pqc` (1.27+, experimental) enforces the hybrid and TLS 1.3, so callers without ML-KEM are refused. Only for meshes where every peer supports it, never on a gateway with partner traffic. Ambient needs it on both istiod and ztunnel
- gRPC Services with long-lived clients are balanced per request by an L7 proxy: Istio ambient waypoint (`istio.io/use-waypoint` label on the Service) and a DestinationRule with `loadBalancer.simple: LEAST_REQUEST` plus `outlierDetection`. ztunnel alone is L4 and pins every call on a connection to one pod
- Judge gRPC balancing by server-side p99 per pod, not by even request counts. No proxy is needed when clients use gRPC `round_robin` against a headless Service

## Metrics Scraping

- Metrics are served on a dedicated container port named `metrics`, separate from the traffic port named `http`. A ServiceMonitor never scrapes the traffic port, even when the app serves `/metrics` there
- The Service declares both named ports, and the ServiceMonitor selects `endpoints[].port: metrics` by name, never by number
- The metrics port is never an `HTTPRoute` backendRef or reachable from the edge. Network rules (security group, NetworkPolicy) open it to the metrics collector only
- Only the stable Service carries the metrics port. Canary and preview Services leave it out, otherwise the same pods are scraped twice
- `interval` and `scrapeTimeout` are written explicitly, with `scrapeTimeout` not above `interval`

## CRDs With Server-Side Defaults

Write CRD default fields explicitly so ArgoCD does not show permanent drift.

| Resource | Fields to spell out |
|----------|---------------------|
| ExternalSecret `data[].remoteRef`, `dataFrom[].extract`, `dataFrom[].find` (ESO before v2.9.0, harmless after) | `conversionStrategy: Default`, `decodingStrategy: None`, `metadataPolicy: None` (not on `find`). On ESO v2.3.0 to v2.6.x only, also `nullBytePolicy: Ignore` (field absent before v2.3.0) |
| ExternalSecret `spec`, `target` | `refreshInterval` (any explicit value), `creationPolicy: Owner`, `deletionPolicy: Retain` |
| ExternalSecret `target.template`, `templateFrom[]` (when used) | `engineVersion: v2`, `mergePolicy: Replace`, `templateFrom[].target: Data` |
| Gateway API `parentRefs`, `backendRefs` | `group`, `kind`, `name`, `namespace` |

Defaults vary by operator version. Read the installed CRD (`kubectl get crd <name> -o yaml`) before relying on the table, and scope any no-drift claim to that version.

Verify with an empty `diff <(kubectl get <kind> <name> -n <ns> -o json | jq -S .spec) <(yq -o json .spec <file> | jq -S .)`.

## Karpenter

- NodePool with a single instance type limits by `limits.nodes`, not cpu or memory
- System and workload pools are separated by a node kind label plus matching taints
- EC2NodeClass AMIs are AL2023 or Bottlerocket (cgroup v2), never AL2. The kubelet `failCgroupV1: false` override is only a short migration bridge. Set `singleProcessOOMKill: true` only for workloads that depend on per-process OOM kills, since cgroup v2 kills the whole container
- Interruption handling belongs to Karpenter: `settings.interruptionQueue` points at the cluster's SQS queue. Remove AWS Node Termination Handler when moving nodes to Karpenter and never run both (two node lifecycle owners cause launch and terminate churn). Karpenter does not drain on rebalance recommendations, so NTH alongside it only when proactive rebalance draining is a hard requirement

## Secrets And Policies

- Secret keys named by value type, consistent across siblings (`Amd64RunnerToken`, `Arm64RunnerToken`)
- Kyverno policies carry `policies.kyverno.io/title` and `policies.kyverno.io/description` annotations and messages in English. VAP and MAP need only an English `message` or `messageExpression`
- Admission policies default to ValidatingAdmissionPolicy and MutatingAdmissionPolicy (CEL in kube-apiserver, no webhook to fail). Kyverno only for generate, cleanup, `verifyImages`, background reports, and external data beyond `paramRef`. An explicit Kyverno request gets Kyverno, and the reply adds one line noting the VAP fit when the rule fits VAP
- Policy and binding ship together. Bindings roll out with `validationActions: ["Warn", "Audit"]`, then `["Deny"]` once nothing legitimate is flagged. Kyverno rules likewise start at `Audit`, then `Enforce`. Check VAP or MAP is served (`kubectl api-resources --api-group=admissionregistration.k8s.io`) before relying on it
- `failurePolicy: Fail` also fires on CEL evaluation errors, so test expressions against real objects first

## Operations

- Never use `kubectl port-forward` for verification; query in-cluster or read resources
- Local app configs point at the service's existing external endpoint, never a port-forward address. A tunnel only for a service with no other reachable route
- Never modify kubeconfig contexts; cluster-changing commands are handed to the user unless they asked Claude to apply

## Review Output

Target is the named commit or path, else the uncommitted diff plus commits ahead of the default branch. Findings ranked by severity, one line each with `file:line`, then the validation results. Checks masked by a blocker run on a patched copy labeled probe. No praise, no restating unchanged code.

## Validation

- `helm lint --strict` and `helm template` for every values file in use, with `--api-versions <group/version/Kind>` for each `.Capabilities`-guarded kind, piped to `kubeconform -strict`
- Every template file the change adds or edits declares at most one resource: `grep -c '^kind:' templates/<file>` on the source, not the render, prints 0 or 1, or more only when an `if`/`else` picks one of the kinds. The result is reported as a line of its own, and files that were already in breach are listed with it
- A values file with a misspelled root or `config` key fails `helm template`, and so does a wrong type (`--set tolerations=abc`). In the first of the two releases only the wrong type fails
- Every root key read as `.Values.<key>` under `templates/` exists in values.yaml
- `helm unittest` when `tests/` exists
- `helm-docs --sort-values-order=file` regenerated when annotations changed. `git diff -U0 -- values.yaml | grep '^+.*# -- ' | awk 'length($0)>121'` returns nothing
- Wrapper chart: `helm show values <chart> --version <v>` diffed against the dependency block leaves only intended overrides
- Rendered charts and raw manifests: `kubeconform -strict -summary -schema-location default -schema-location 'https://raw.githubusercontent.com/datreeio/CRDs-catalog/main/{{.Group}}/{{.ResourceKind}}_{{.ResourceAPIVersion}}.json'` passes
- `kubectl apply --dry-run=server` passes where cluster access exists
- A scraped workload's rendered Service has distinct `http` and `metrics` ports, its ServiceMonitor references `metrics`, and the target shows `up == 1` in the metrics backend after rollout
