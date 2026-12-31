# Installation

The [Helm](https://helm.sh/) chart is distributed as an OCI artifact and installs next to Argo CD.

## Install

List the published chart versions with [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md):

```bash
crane ls ghcr.io/younsl/charts/argocd-canary-gate
```

Then install the chart:

```bash
helm install argocd-canary-gate \
  oci://ghcr.io/younsl/charts/argocd-canary-gate \
  --namespace argocd \
  --values values.yaml
```

Set `replicaCount` to 2 or more in production. The default is 1, and a gate outage blocks syncs. See [Failure modes](failure-modes.md).

## Serving certificate

The chart generates its own serving certificate, so [cert-manager](https://cert-manager.io/docs/) is not required. On `helm upgrade` it reuses the certificate already in the cluster.

A renderer without cluster access, such as Argo CD, cannot look up that certificate and generates a new one on every render. Set `webhook.certManager.enabled: true` there to leave the certificate to cert-manager.

## RBAC

No Argo CD API token is needed. Everything the verdict depends on is in the admission request or read from the Kubernetes API of the cluster the gate runs in.

| Scope | Resource | Verbs | Used for |
| --- | --- | --- | --- |
| Cluster | `rollouts` | `get`, `list`, `watch` | Reading Rollout state in destination namespaces |
| Argo CD namespace | `events` | `create`, `patch` | Recording blocked and warned verdicts |
| Argo CD namespace | `applications` | `get` | Resolving an Application by name for the [UI extension](ui-extension.md) |

## Values reference

See the [chart README](../charts/argocd-canary-gate/README.md) for the full values table.

## Conclusion

The chart installs without cert-manager or an Argo CD API token. For production, run at least two replicas, and hand the certificate to cert-manager when Argo CD renders the chart.
