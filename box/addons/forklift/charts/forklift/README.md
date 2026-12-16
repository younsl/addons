# forklift

![Version: 0.27.0](https://img.shields.io/badge/Version-0.27.0-informational?style=flat-square) ![Type: application](https://img.shields.io/badge/Type-application-informational?style=flat-square) ![AppVersion: 0.24.0](https://img.shields.io/badge/AppVersion-0.24.0-informational?style=flat-square)

Lightweight Kubernetes-native artifact repository (Maven, npm, Cargo, Go, PyPI) with proxy caching and supply-chain controls (age policy, package approval, vulnerability scanning)

**Homepage:** <https://github.com/younsl/addons/tree/main/box/addons/forklift>

## Requirements

| Repository | Name | Version |
|------------|------|---------|
| https://seaweedfs.github.io/seaweedfs/helm | seaweedfs | 4.55.0 |

## Installation

### List available versions

This chart is distributed via OCI registry, so you need to use [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md) instead of `helm search repo` to discover available versions:

```console
crane ls ghcr.io/younsl/charts/forklift
```

If you need to install crane on macOS, you can easily install it using [Homebrew](https://brew.sh/), the package manager.

```bash
brew install crane
```

### Install the chart

Install the chart with the release name `forklift`:

```console
helm install forklift oci://ghcr.io/younsl/charts/forklift
```

Install with custom values:

```console
helm install forklift oci://ghcr.io/younsl/charts/forklift -f values.yaml
```

Install a specific version:

```console
helm install forklift oci://ghcr.io/younsl/charts/forklift --version 0.27.0
```

### Install from local chart

Download forklift chart and install from local directory:

```console
helm pull oci://ghcr.io/younsl/charts/forklift --untar --version 0.27.0
helm install forklift ./forklift
```

The `--untar` option downloads and unpacks the chart files into a directory for easy viewing and editing.

## Upgrade

```console
helm upgrade forklift oci://ghcr.io/younsl/charts/forklift
```

## Uninstall

```console
helm uninstall forklift
```

## Configuration

The following table lists the configurable parameters and their default values.

## Values

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| installationMode | string | `""` | Topology preset: "", standalone, activePassive or activeActive. |
| replicaCount | int | `2` | Number of server pods. standalone forces 1, activePassive raises it to at least 2, and in activeActive it is the number of API pods. |
| revisionHistoryLimit | int | `10` | Number of old ReplicaSets to retain for rollback. |
| strategy | object | `{}` | Deployment update strategy. Empty auto-selects: RollingUpdate for the s3 backend, Recreate for fs. |
| image.registry | string | `"ghcr.io"` | Image registry host. Empty folds the host into `repository`. |
| image.repository | string | `"younsl/forklift"` | Image repository. |
| image.pullPolicy | string | `"IfNotPresent"` | Image pull policy. |
| image.tag | string | `""` | Image tag. Empty uses the chart appVersion. |
| image.digest | string | `""` | Image digest (`sha256:...`). When set, appended to the tag as `tag@digest` and takes precedence. |
| imagePullSecrets | list | `[]` | Image pull secrets for private registries. |
| nameOverride | string | `""` | Override the chart name portion of resource names. |
| fullnameOverride | string | `""` | Override the fully qualified resource name. |
| ha.enabled | bool | `nil` | Enable leader election. Auto-derived from replicaCount > 1 when left null. |
| ha.leaseName | string | `""` | Lease object name. Defaults to the release fullname when empty. |
| ha.leaseDuration | string | `"15s"` | Duration that non-leader candidates wait before attempting to acquire leadership. |
| ha.renewDeadline | string | `"10s"` | Deadline for the leader to renew the lease before giving up leadership. |
| ha.retryPeriod | string | `"2s"` | Interval between leadership acquisition attempts. |
| replication.enabled | bool | `false` | Enable PV-based replication (StatefulSet, per-pod RWO PVC). Mutually exclusive with shared RWX mode. |
| replication.interval | string | `"30s"` | Standby pull interval; the bounded data-loss window on failover. |
| replication.token | string | `""` | Bearer token for internal replication endpoints. Empty generates one into the chart Secret. |
| replication.podManagementPolicy | string | `"Parallel"` | StatefulSet pod management policy: Parallel or OrderedReady. |
| persistence.enabled | bool | `true` | Enable persistent storage. When false, data is lost on pod restart. |
| persistence.storageClass | string | `""` | StorageClass for the PVC. Uses the cluster default when empty. |
| persistence.accessModes | list | `["ReadWriteMany"]` | PVC access modes. MUST be ReadWriteMany for replicaCount > 1. |
| persistence.size | string | `"20Gi"` | PVC storage size. |
| persistence.annotations | object | `{}` | Annotations to add to the PVC. |
| storage.backend | string | `"fs"` | Storage backend: "fs" or "s3". Bundled SeaweedFS (seaweedfs.enabled) forces s3. |
| storage.s3.bucket | string | `""` | S3 bucket. With bundled SeaweedFS, defaults to the first createBuckets entry, else "forklift". |
| storage.s3.prefix | string | `""` | Key prefix within the bucket. |
| storage.s3.region | string | `""` | AWS region. Empty uses the AWS default chain. |
| storage.s3.endpoint | string | `""` | S3-compatible endpoint. Defaults to the bundled SeaweedFS. |
| storage.s3.forcePathStyle | bool | `false` | Path-style addressing. Forced on with bundled SeaweedFS. |
| storage.s3.metaSyncInterval | string | `"30s"` | Standby poll cadence, and in snapshot mode the upload cadence and failover data-loss window (plus up to 15m of pacing for a large snapshot). In wal mode the leader ships every 5s. |
| storage.s3.metaSyncMode | string | `"wal"` | How the leader publishes metadata: wal (append-only WAL segments on a base copy) or snapshot (a whole snapshot per change). Readers follow either, so it can change between terms. |
| storage.s3.metaCompression | string | `"zstd"` | Metadata snapshot upload encoding: zstd or none. Readers accept both. Set none and let one upload finish before rolling back to a forklift without this setting. |
| storage.s3.existingSecret | string | `""` | Secret with access-key-id, secret-access-key, optional admin-token. Empty uses IRSA/Pod Identity. |
| storage.s3.provider | string | `""` | Store for admin metrics: aws, minio, rustfs, seaweedfs, garage or generic. Empty auto-detects. |
| storage.s3.adminEndpoint | string | `""` | Admin API URL when not the S3 endpoint (SeaweedFS master, Garage admin). |
| storage.s3.adminToken | string | `""` | Garage admin token, without ".". Ignored with existingSecret. |
| storage.s3.createBucket | bool | `false` | Create the bucket at boot when missing. Forced on with bundled SeaweedFS. |
| storage.migration.enabled | bool | `false` | Run the migration Job and keep forklift at 0 replicas. |
| storage.migration.sourceObjectStorage.endpoint | string | `""` | Source S3 endpoint. Empty is AWS S3. |
| storage.migration.sourceObjectStorage.bucket | string | `""` | Source bucket. Required. |
| storage.migration.sourceObjectStorage.prefix | string | `""` | Source key prefix. |
| storage.migration.sourceObjectStorage.region | string | `""` | Source region. |
| storage.migration.sourceObjectStorage.forcePathStyle | bool | `true` | Source path-style addressing. |
| storage.migration.sourceObjectStorage.existingSecret | string | `""` | Secret with the source access-key-id and secret-access-key. Empty uses IRSA/Pod Identity. |
| storage.migration.runId | string | `""` | Change to rerun a Job whose settings are unchanged. The Job name hashes every setting. |
| storage.migration.concurrency | int | `8` | Blobs copied in parallel. |
| storage.migration.dryRun | bool | `false` | Run preflight and report the plan without copying. |
| storage.migration.overwriteMeta | bool | `false` | Replace a metadata snapshot already in the target. |
| storage.migration.allowMissingSourceBlobs | bool | `false` | Carry over metadata whose blobs are already missing in the source. |
| storage.migration.wait | string | `"3m"` | Wait for forklift pods to exit and the Lease to free. |
| storage.migration.activeDeadlineSeconds | int | `21600` | Job deadline in seconds. |
| storage.migration.ttlSecondsAfterFinished | int | `86400` | Seconds a finished Job is kept. |
| storage.migration.verify | string | `"sample"` | Postflight blob re-hash after the copy: off, sample or full. |
| storage.migration.verifySamplePercent | int | `5` | Share of named blobs re-hashed in sample mode, at least 20 blobs. |
| storage.migration.stagingSizeLimit | string | `""` | Staging emptyDir size limit. Must fit concurrency times the largest blob. |
| storage.migration.resources | object | `{}` | Job resources. |
| storage.migration.podAnnotations | object | `{"karpenter.sh/do-not-disrupt":"true"}` | Job pod annotations. Karpenter must not evict a running copy. |
| storage.migration.extraPodSpec | object | `{}` | Extra Pod spec fields, e.g. runtimeClassName. Fields the chart already renders are rejected. |
| database.type | string | `""` | Metadata backend: sqlite, internal (PostgreSQL deployed by this chart) or external. Empty picks internal for installationMode=activeActive and sqlite otherwise. |
| database.maxConnections | int | `16` | PostgreSQL sessions each forklift pod opens, split between writes and reads. |
| database.schema | string | `""` | PostgreSQL schema holding the tables, created at startup when missing. Empty uses the server default. |
| database.migration.enabled | bool | `false` | Run the database migration Job and keep forklift at 0 replicas. |
| database.migration.runId | string | `""` | Change to rerun a Job whose settings are unchanged. The Job name hashes every setting. |
| database.migration.dryRun | bool | `false` | Check the source and the target and report without copying. |
| database.migration.overwrite | bool | `false` | Empty the target tables first instead of refusing a target that already holds rows. |
| database.migration.skipOrphans | bool | `false` | Leave out rows that reference a missing parent row instead of failing. |
| database.migration.wait | string | `"3m"` | Wait for forklift pods to exit and the Lease to free. |
| database.migration.activeDeadlineSeconds | int | `21600` | Job deadline in seconds. |
| database.migration.ttlSecondsAfterFinished | int | `86400` | Seconds a finished Job is kept. |
| database.migration.stagingSizeLimit | string | `""` | Staging emptyDir size limit. The rebuilt SQLite file needs about twice its size. |
| database.migration.resources | object | `{}` | Job resources. |
| database.migration.podAnnotations | object | `{"karpenter.sh/do-not-disrupt":"true"}` | Job pod annotations. Karpenter must not evict a running copy. |
| database.migration.extraPodSpec | object | `{}` | Extra Pod spec fields, e.g. runtimeClassName. Fields the chart already renders are rejected. |
| database.internal.image.registry | string | `"docker.io"` | Image registry host. Empty folds the host into `repository`. |
| database.internal.image.repository | string | `"postgres"` | Image repository. |
| database.internal.image.pullPolicy | string | `"IfNotPresent"` | Image pull policy. |
| database.internal.image.tag | string | `"17.12"` | Image tag. |
| database.internal.image.digest | string | `""` | Image digest (`sha256:...`). When set, appended to the tag as `tag@digest` and takes precedence. |
| database.internal.password | string | `""` | Password of the forklift database user. Empty generates one into the chart Secret and keeps it across upgrades. Set it explicitly under GitOps tools that render without cluster access, since the server only reads it when the volume is first initialized. |
| database.internal.args | list | `[]` | Extra arguments for the postgres server, for example ["-c", "max_connections=200"]. |
| database.internal.persistence.enabled | bool | `true` | Keep the database on a PersistentVolume. When false, metadata is lost on pod restart. |
| database.internal.persistence.storageClass | string | `""` | StorageClass for the PVC. Uses the cluster default when empty. |
| database.internal.persistence.size | string | `"8Gi"` | PVC storage size. |
| database.internal.persistence.annotations | object | `{}` | Annotations to add to the PVC. |
| database.internal.persistence.existingClaim | string | `""` | Use an existing PVC instead of creating one. |
| database.internal.resources | object | `{"limits":{"memory":"512Mi"},"requests":{"cpu":"100m","memory":"256Mi"}}` | Container resource requests and limits. |
| database.internal.podSecurityContext | object | `{"fsGroup":999,"runAsGroup":999,"runAsNonRoot":true,"runAsUser":999}` | Pod-level security context. The image runs as the postgres user (999). |
| database.internal.securityContext | object | `{"allowPrivilegeEscalation":false,"capabilities":{"drop":["ALL"]},"readOnlyRootFilesystem":true}` | Container-level security context. |
| database.internal.terminationGracePeriodSeconds | int | `60` | Seconds the server gets to shut down cleanly. |
| database.internal.podAnnotations | object | `{}` | Annotations to add to the pod. |
| database.internal.podLabels | object | `{}` | Labels to add to the pod. |
| database.internal.nodeSelector | object | `{}` | Node selector for the pod. |
| database.internal.tolerations | list | `[]` | Tolerations for the pod. |
| database.internal.affinity | object | `{}` | Affinity for the pod. |
| database.external.host | string | `""` | Server host name. Required when type is external. |
| database.external.port | int | `5432` | Server port. |
| database.external.name | string | `"forklift"` | Database name. |
| database.external.user | string | `"forklift"` | Database user. |
| database.external.sslMode | string | `"require"` | TLS mode, as in libpq: disable, prefer, require, verify-ca or verify-full. prefer and require encrypt without checking the server certificate. verify-ca checks it against the system roots, caBundle below and outbound.caBundle, and verify-full also checks the host name. |
| database.external.caBundle.configMap | string | `""` | ConfigMap with the CA certificates (PEM) of the database server, trusted for the database connection only. Read by sslMode verify-ca and verify-full, and rejected with any other mode. Managed services such as Amazon RDS sign with their own CA. Empty disables. |
| database.external.caBundle.key | string | `"ca.crt"` | Key in the ConfigMap holding the PEM bundle. |
| database.external.password | string | `""` | Password given inline, stored in the chart Secret. Prefer existingSecret. |
| database.external.existingSecret | string | `""` | Existing Secret holding the password. |
| database.external.existingSecretKey | string | `"password"` | Key of the password in existingSecret. |
| worker.replicaCount | int | `1` | Number of worker pods. One is enough, a second only shortens the gap after a node failure. |
| worker.resources | object | `{}` | Container resource requests and limits. Empty reuses `resources`. |
| worker.nodeSelector | object | `{}` | Node selector for worker pods. Empty reuses `nodeSelector`. |
| worker.affinity | object | `{}` | Affinity rules for worker pods. Empty reuses `affinity`. |
| worker.tolerations | list | `[]` | Tolerations for worker pods. Empty reuses `tolerations`. |
| worker.topologySpreadConstraints | list | `[]` | Topology spread constraints for worker pods. The top-level ones select API pods, so they are not reused. |
| seaweedfs.enabled | bool | `true` | Deploy bundled SeaweedFS. |
| seaweedfs.master.enabled | bool | `false` |  |
| seaweedfs.volume.enabled | bool | `false` |  |
| seaweedfs.filer.enabled | bool | `false` |  |
| seaweedfs.s3.credentials.admin.accessKey | string | `"forklift"` | S3 admin access key. CHANGE for non-dev use. |
| seaweedfs.s3.credentials.admin.secretKey | string | `"forklift-seaweedfs-change-me"` | S3 admin secret key. CHANGE for non-dev use. |
| seaweedfs.allInOne.enabled | bool | `true` | Single-pod master, volume, filer and S3. |
| seaweedfs.allInOne.s3.enabled | bool | `true` |  |
| seaweedfs.allInOne.s3.enableAuth | bool | `true` |  |
| seaweedfs.allInOne.s3.existingConfigSecret | string | `"forklift-seaweedfs-s3-config"` | Secret the chart writes the S3 identities file to, admin only, so every render (Argo CD included) is identical. Empty uses the subchart's generated one. |
| seaweedfs.allInOne.s3.createBuckets | list | `[]` | Buckets the subchart's post-install hook Job creates, for lock, versioning, TTL or anonymous read. Empty skips the Job, since forklift creates its own bucket at boot. |
| seaweedfs.allInOne.data.type | string | `"persistentVolumeClaim"` | Data volume type. |
| seaweedfs.allInOne.data.size | string | `"10Gi"` | Data volume size. |
| seaweedfs.allInOne.data.storageClass | string | `nil` | Data PVC storage class. Null uses the cluster default. |
| seaweedfs.allInOne.resources.requests.memory | string | `"256Mi"` |  |
| seaweedfs.allInOne.affinity | string | `"podAntiAffinity:\n  requiredDuringSchedulingIgnoredDuringExecution:\n    - labelSelector:\n        matchLabels:\n          app.kubernetes.io/name: {{ template \"seaweedfs.name\" . }}\n          app.kubernetes.io/instance: {{ .Release.Name }}\n          app.kubernetes.io/component: seaweedfs-all-in-one\n      topologyKey: kubernetes.io/hostname\n"` | Pod affinity as a templated multi-line string. Subchart default. |
| seaweedfs.allInOne.tolerations | string | `""` | Pod tolerations as a multi-line string. Subchart default. |
| auth.anonymousRead | bool | `false` | Allow unauthenticated read (pull) access. |
| auth.sessionTTL | string | `"12h"` | Session cookie lifetime. |
| auth.inactivityLockDays | int | `60` | Days without a sign-in or token use after which an account expires and stays locked until an administrator unlocks it. Robot accounts and the bootstrap admin are exempt. 0 turns the policy off. |
| auth.sessionSecret | string | `""` | Session cookie signing secret, shared across replicas. Empty uses a key forklift generates into its metadata database. |
| auth.bootstrap.adminUser | string | `"admin"` | Admin username seeded on first run. |
| auth.bootstrap.adminPassword | string | `""` | Admin password seeded on first run. Empty generates one into the chart Secret (key: bootstrap-admin-password). |
| auth.oidc.enabled | bool | `false` | Enable OIDC single sign-on. |
| auth.oidc.issuerURL | string | `""` | OIDC issuer URL. |
| auth.oidc.clientID | string | `""` | OIDC client ID. |
| auth.oidc.clientSecret | string | `""` | OIDC client secret. Written into the chart's Secret; prefer existingSecret in production. |
| auth.oidc.existingSecret | string | `""` | Read the client secret from this Secret instead, so it never appears in values. |
| auth.oidc.existingSecretKey | string | `"oidc-client-secret"` | Key holding the client secret, in either the chart's Secret or existingSecret. |
| auth.oidc.redirectURL | string | `""` | OIDC redirect URL. |
| auth.oidc.usernameClaim | string | `"preferred_username"` | Token claim used as the username. |
| auth.oidc.groupsClaim | string | `"groups"` | Token claim used for group membership. |
| auth.rbac.enabled | bool | `true` | Enable declarative RBAC. When false, roles are managed only through the UI/API. |
| auth.rbac.policyDefault | string | `"readonly"` | Default role for every authenticated user (ArgoCD policy.default). Empty means deny-all until a role is granted. |
| auth.rbac.policy | string | `"# The `administrator` role (*, every permission) is created automatically\n# for the bootstrap admin on first run, so it is not declared here.\n# Reference it in grant lines below to assign full access to others.\n#\n# repo.* permissions take a repository glob as the object. Every other\n# permission is global and takes `*`.\n\n# readonly: read-only (pull) access to every repository. Default role for\n# all authenticated users.\np, readonly, repo, read, *, allow\n\n# auditor (security engineer): read-only across the administrative\n# surfaces, package approval decisions, security policy edits, insights\n# management and repository reads, but no repository administration and no\n# access to upstream credentials. Drop the `repo, security` line to leave\n# the Security tab read-only while keeping approval rights.\np, auditor, audit, read, *, allow\np, auditor, user, read, *, allow\np, auditor, role, read, *, allow\np, auditor, approval, read, *, allow\np, auditor, notification, read, *, allow\np, auditor, insights, read, *, allow\np, auditor, insights, write, *, allow\np, auditor, repo, approve, *, allow\np, auditor, repo, security, *, allow\np, auditor, repo, read, *, allow\n\n# Example: developers can pull and push to team repositories.\n# p, developer, repo, read, team-a-*, allow\n# p, developer, repo, write, team-a-*, allow\n\n# Example: map a Keycloak group and a specific user to roles.\n# g, group:/platform-admins, administrator\n# g, user:alice, developer\n"` | ArgoCD-style policy: "p, <role>, <category>, <verb>, <object>, allow" grants the <category>.<verb> permission ("repo, read, team-a-*" is repo.read on team-a-*, "user, read, *" is the global user.read, "*, *, *" is everything) and "g, <group:name|user:name>, <role>" assigns roles. |
| auth.rbac.accounts | list | `[]` | Declarative local accounts. Passwords are set here or generated into the chart Secret (key: local-user-<name>-password). |
| audit.enabled | bool | `true` | Enable the audit log. |
| audit.retention | string | `"2160h"` | Retention period; the leader prunes older entries. "0" keeps them forever. |
| audit.downloadRetention | string | `"168h"` | Shorter retention for artifact download entries, except refused (401, 403) ones. Artifact download counts come from daily totals and are unaffected. "0", or a value not below `retention`, applies `retention`. |
| uiUpload.enabled | bool | `true` | Enable component-aware artifact upload through the management API and web UI. |
| uiUpload.maxDuration | string | `"30m"` | Maximum wall-clock duration of one upload request. |
| uiUpload.maxConcurrent | int | `4` | Maximum process-wide concurrent upload requests. |
| uiUpload.maxConcurrentUser | int | `2` | Maximum concurrent upload requests for one authenticated principal. |
| uiUpload.maxAssets | int | `16` | Maximum number of uploaded files in one publication. |
| uiUpload.maxFileBytes | string | `"256MiB"` | Maximum size of one non-Go uploaded file. Also bounds npm, PyPI, and Cargo publishes; the npm publish document is held in memory at about 4/3 of this plus 64MiB. |
| uiUpload.maxBatchBytes | string | `"512MiB"` | Maximum total file bytes in one publication. The multipart request limit is this plus about 1MiB of manifest and fields. |
| uiUpload.goMaxZipBytes | string | `"500MiB"` | Maximum Go module zip size; cannot exceed the GOPROXY protocol limit. |
| vuln.osvUrl | string | `"https://api.osv.dev"` | OSV API base URL used to scan requested versions. Empty disables scanning. |
| vuln.rescanInterval | string | `"6h"` | How often stale scan results are re-queried. |
| vuln.ttl | string | `"24h"` | Age at which a scan result is considered stale. |
| vuln.workers | int | `6` | Concurrent scan workers draining the queue. |
| license.depsDevUrl | string | `"https://api.deps.dev"` | deps.dev API base URL used to resolve package licenses. Empty disables resolution. |
| license.rescanInterval | string | `"24h"` | How often stale license results are re-queried. |
| license.ttl | string | `"168h"` | Age at which a license result is considered stale. |
| license.workers | int | `6` | Concurrent resolution workers draining the queue. |
| coverageScanning.enabled | bool | `false` | Turn coverage scanning on. Off by default: a Git token already in the environment must not start a crawl on its own. |
| coverageScanning.provider | string | `"gitlab"` | Git host product. `gitlab`, or `github` for GitHub Enterprise Server (3.x) and github.com. |
| coverageScanning.url | string | `""` | Git host web base URL, e.g. https://gitlab.example.com or https://github.example.com. Required when enabled. |
| coverageScanning.token | string | `""` | Access token. GitLab needs read_api, GitHub needs repo (classic) or Contents and Metadata read (fine-grained). Prefer existingSecret. |
| coverageScanning.existingSecret | string | `""` | Read the token from this Secret instead, so it never appears in values. |
| coverageScanning.existingSecretKey | string | `""` | Key holding the token, in either the chart's Secret or existingSecret. Empty uses `coverage-<provider>-token`. |
| externalUrl | string | `""` | Public base URL (e.g. https://forklift.example.com) for generated metadata URLs. Empty uses the request host. |
| outbound.proxy.https | string | `""` | Proxy URL for outbound HTTPS requests (HTTPS_PROXY). Empty connects directly. |
| outbound.proxy.http | string | `""` | Proxy URL for outbound plain HTTP requests (HTTP_PROXY). Empty connects directly. |
| outbound.proxy.noProxy | list | `[]` | Hosts, domains (.example.com) and CIDRs that bypass the proxy, added to the in-cluster defaults. |
| outbound.caBundle.configMap | string | `""` | ConfigMap with private CA certificates (PEM) trusted on top of the system roots. Empty disables. |
| outbound.caBundle.key | string | `"ca.crt"` | Key in the ConfigMap holding the PEM bundle. |
| seedDefaultRepos | bool | `true` | Seed default proxy and hosted repositories on first run. Idempotent. |
| log.level | string | `"info"` | Log level (debug, info, warn, error). |
| log.format | string | `"json"` | Log format (json, text). |
| serviceAccount.create | bool | `true` | Create a ServiceAccount. |
| serviceAccount.annotations | object | `{}` | Annotations to add to the ServiceAccount (e.g. IRSA role ARN). |
| serviceAccount.name | string | `""` | ServiceAccount name. Generated from the fullname when empty. |
| serviceAccount.imagePullSecrets | list | `[]` | Image pull secrets set on the ServiceAccount, separate from the pod-level imagePullSecrets. |
| rbac.create | bool | `true` | Create Role/RoleBinding for the leader-election Lease. |
| service.type | string | `"ClusterIP"` | Service type. |
| service.port | int | `80` | Service port for HTTP traffic. |
| service.metricsPort | int | `8081` | Service port exposing Prometheus metrics (container port 8081). |
| service.annotations | object | `{}` | Annotations to add to the Service. |
| service.trafficDistribution | string | `""` | Traffic distribution preference (e.g. PreferClose). Empty omits the field. |
| service.headless.annotations | object | `{}` | Annotations to add to the headless Service. |
| service.headless.trafficDistribution | string | `""` | Traffic distribution for the headless Service. Empty omits the field. |
| gateway.enabled | bool | `false` | Enable HTTPRoute. |
| gateway.name | string | `""` | HTTPRoute name. Defaults to the release fullname when empty. |
| gateway.parentRefs | list | `[{"group":"gateway.networking.k8s.io","kind":"Gateway","name":"main-gateway","namespace":"gateway-system","sectionName":"https"}]` | Parent Gateway references. |
| gateway.hostnames | list | `["forklift.example.com"]` | Hostnames for the route. |
| gateway.rules | list | `[{"backendRefs":[{"group":"","kind":"Service","name":"","port":"","weight":1}],"filters":[],"matches":[{"path":{"type":"PathPrefix","value":"/"}}]}]` | HTTP route rules. |
| gateway.rules[0].filters | list | `[]` | HTTPRoute filters. |
| gateway.rules[0].backendRefs | list | `[{"group":"","kind":"Service","name":"","port":"","weight":1}]` | HTTPBackendRefs. Empty name/port default to the chart Service and service.port. |
| podAnnotations | object | `{}` | Annotations to add to pods. |
| podLabels | object | `{}` | Labels to add to pods. |
| podSecurityContext | object | `{"fsGroup":65532,"runAsGroup":65532,"runAsNonRoot":true,"runAsUser":65532}` | Pod-level security context. |
| securityContext | object | `{"allowPrivilegeEscalation":false,"capabilities":{"drop":["ALL"]},"readOnlyRootFilesystem":true}` | Container-level security context. |
| resources | object | `{"limits":{"memory":"256Mi"},"requests":{"cpu":"50m","memory":"128Mi"}}` | Container resource requests and limits. |
| resizePolicy | list | `[{"resourceName":"cpu","restartPolicy":"NotRequired"},{"resourceName":"memory","restartPolicy":"RestartContainer"}]` | In-place vertical scaling policy: CPU in place, restart on memory resize. |
| probes.startupProbe | object | `{"failureThreshold":60,"httpGet":{"path":"/healthz","port":"http"},"periodSeconds":5,"timeoutSeconds":1}` | Startup probe configuration. Holds off liveness while the boot restores the S3 snapshot and runs migrations; empty object disables it. |
| probes.livenessProbe | object | `{"failureThreshold":3,"httpGet":{"path":"/healthz","port":"http"},"initialDelaySeconds":5,"periodSeconds":10,"timeoutSeconds":1}` | Liveness probe configuration. It starts only after the startup probe succeeds. |
| probes.readinessProbe | object | `{"failureThreshold":3,"httpGet":{"path":"/readyz","port":"http"},"initialDelaySeconds":3,"periodSeconds":5,"timeoutSeconds":1}` | Readiness probe configuration. timeoutSeconds stays above the handler's own 750ms database bound. |
| podDisruptionBudget.enabled | bool | `true` | Create a PodDisruptionBudget to keep replicas available during disruptions. |
| podDisruptionBudget.minAvailable | int | `1` | Minimum number of available replicas. |
| podDisruptionBudget.unhealthyPodEvictionPolicy | string | `"AlwaysAllow"` | Eviction policy for unhealthy pods: AlwaysAllow or IfHealthyBudget. |
| mcp.enabled | bool | `false` | Deploy the forklift-mcp server as its own pod. |
| mcp.image.registry | string | `"ghcr.io"` | MCP image registry host. Set empty to fold the host into `repository`. |
| mcp.image.repository | string | `"younsl/forklift-mcp"` | MCP image repository (path under the registry). |
| mcp.image.pullPolicy | string | `"IfNotPresent"` | MCP image pull policy. |
| mcp.image.tag | string | `"0.3.3"` | MCP image tag. Released independently of forklift, so no appVersion fallback. |
| mcp.image.digest | string | `""` | MCP image digest (`sha256:...`). When set, appended to the tag as `tag@digest` and takes precedence. |
| mcp.replicaCount | int | `1` | Number of MCP replicas. Keep 1: MCP sessions live in pod memory. |
| mcp.upstreamURL | string | `""` | forklift API base URL to proxy to. Empty targets this release's Service. |
| mcp.token | object | `{"existingSecret":"","key":"token"}` | Optional fallback token Secret for clients that cannot send an Authorization header. |
| mcp.token.existingSecret | string | `""` | Existing Secret holding the fallback token. Empty disables the fallback. |
| mcp.token.key | string | `"token"` | Key in that Secret holding the token. |
| mcp.service.type | string | `"ClusterIP"` | Service type for the MCP endpoint. |
| mcp.service.port | int | `80` | Service port for the MCP endpoint (container port 8080). |
| mcp.service.metricsPort | int | `8081` | Service port exposing MCP metrics (container port 8081), separate from MCP traffic. |
| mcp.service.annotations | object | `{}` | Annotations to add to the MCP Service. |
| mcp.service.trafficDistribution | string | `""` | Traffic distribution preference (e.g. PreferClose). Empty omits the field. |
| mcp.gateway.enabled | bool | `false` | Enable HTTPRoute for the MCP endpoint. |
| mcp.gateway.name | string | `""` | MCP HTTPRoute name. Defaults to <fullname>-mcp when empty. |
| mcp.gateway.parentRefs | list | `[{"group":"gateway.networking.k8s.io","kind":"Gateway","name":"main-gateway","namespace":"gateway-system","sectionName":"https"}]` | Parent Gateway references for the MCP route. |
| mcp.gateway.hostnames | list | `["forklift-mcp.example.com"]` | Hostnames for the MCP route. |
| mcp.gateway.rules | list | `[{"backendRefs":[{"group":"","kind":"Service","name":"","port":"","weight":1}],"filters":[],"matches":[{"path":{"type":"PathPrefix","value":"/"}}]}]` | MCP HTTP route rules. |
| mcp.gateway.rules[0].filters | list | `[]` | HTTPRoute filters. |
| mcp.gateway.rules[0].backendRefs | list | `[{"group":"","kind":"Service","name":"","port":"","weight":1}]` | HTTPBackendRefs. Empty name/port default to the MCP Service and mcp.service.port. |
| mcp.serviceMonitor.enabled | bool | `false` | Create a Prometheus Operator ServiceMonitor for the MCP server. |
| mcp.serviceMonitor.interval | string | `"30s"` | Scrape interval. |
| mcp.serviceMonitor.scrapeTimeout | string | `""` | Scrape timeout. Uses the Prometheus default when empty. |
| mcp.serviceMonitor.additionalLabels | object | `{}` | Additional labels for the MCP ServiceMonitor (e.g. release selector). |
| mcp.resources | object | `{"limits":{"memory":"64Mi"},"requests":{"cpu":"10m","memory":"32Mi"}}` | Resource requests and limits for the MCP container. |
| mcp.resizePolicy | list | `[{"resourceName":"cpu","restartPolicy":"NotRequired"},{"resourceName":"memory","restartPolicy":"RestartContainer"}]` | In-place vertical scaling policy: CPU in place, restart on memory resize. |
| mcp.podAnnotations | object | `{}` | Annotations to add to MCP pods. |
| mcp.podLabels | object | `{}` | Labels to add to MCP pods. |
| mcp.nodeSelector | object | `{}` | Node selector for MCP pod scheduling. |
| mcp.tolerations | list | `[]` | Tolerations for MCP pod scheduling. |
| mcp.affinity | object | `{}` | Affinity rules for MCP pod scheduling. |
| mcp.extraPodSpec | object | `{}` | Extra Pod spec fields, e.g. runtimeClassName. Fields the chart already renders are rejected. |
| mcp.priorityClassName | string | `""` | Priority class name for MCP pods. Empty uses the cluster default. |
| mcp.extraEnv | list | `[]` | Raw environment variables appended to the MCP container. |
| serviceMonitor.enabled | bool | `false` | Create a Prometheus Operator ServiceMonitor. |
| serviceMonitor.interval | string | `"30s"` | Scrape interval. |
| serviceMonitor.scrapeTimeout | string | `""` | Scrape timeout. Uses the Prometheus default when empty. |
| serviceMonitor.additionalLabels | object | `{}` | Additional labels for the ServiceMonitor (e.g. release selector). |
| nodeSelector | object | `{}` | Node selector for pod scheduling. |
| tolerations | list | `[]` | Tolerations for pod scheduling. |
| affinity | object | `{}` | Affinity rules for pod scheduling. |
| extraPodSpec | object | `{}` | Extra Pod spec fields, e.g. runtimeClassName. Fields the chart already renders are rejected. |
| topologySpreadConstraints | list | `[]` | Topology spread constraints for pod scheduling. |
| priorityClassName | string | `""` | Priority class name for pod scheduling. Empty uses the cluster default. |
| dnsPolicy | string | `""` | Pod DNS policy. Empty uses the cluster default. |
| dnsConfig | object | `{}` | Pod DNS configuration. Required when dnsPolicy is None. |
| extraEnv | list | `[]` | Raw environment variables appended to the container. |
| extraArgs | list | `[]` | Raw CLI flags appended to the container args (after the scan flags). |
| extraObjects | list | `[]` | Arbitrary additional manifests to render (each value is templated). |

## Source Code

* <https://github.com/younsl/addons/tree/main/box/addons/forklift/charts/forklift>

## Maintainers

| Name | Email | Url |
| ---- | ------ | --- |
| younsl | <cysl@kakao.com> | <https://github.com/younsl> |

## License

This chart is licensed under the Apache License 2.0. See [LICENSE](https://github.com/younsl/addons/blob/main/LICENSE) for details.

## Contributing

This repository does not accept external contributions. Pull requests and issues are disabled.

----------------------------------------------
Autogenerated from chart metadata using [helm-docs v1.14.2](https://github.com/norwoodj/helm-docs/releases/v1.14.2)
