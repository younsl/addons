# How it works

Why the gate sits in admission, and how it decides whether a sync may proceed.

## Why a webhook

A sync is a write that sets the Application's `operation` field, and [admission](https://kubernetes.io/docs/reference/access-authn-authz/extensible-admission-controllers/) is the one place every path takes: the UI Sync button, [`argocd app sync`](https://argo-cd.readthedocs.io/en/stable/user-guide/commands/argocd_app_sync/), and the [REST API](https://argo-cd.readthedocs.io/en/stable/developer-guide/api-docs/) all pass through it. Argo CD renders the denial verbatim in its error toast.

## What it checks

What the gate can see depends on where the Application deploys to:

| Destination | Judged by |
| --- | --- |
| The cluster the gate runs in | The status of each Rollout |
| Any other cluster | The health Argo CD reports for the Application |

### Rollout status

The gate lists the Rollouts in the Application's destination namespace, or cluster-wide when there is none. It keeps those whose tracking annotation (`argocd.argoproj.io/tracking-id`) names the Application, or whose tracking label does when there is no annotation. A Rollout counts as mid-update when any of these hold:

| Signal | Meaning |
| --- | --- |
| `status.stableRS != status.currentPodHash` | Traffic is split between two revisions |
| `status.pauseConditions` non-empty | The canary is waiting at a pause step or for manual promotion |
| `status.abort: true` | The update is rolling back to stable and has not arrived |

A first deploy carries no stable hash and passes, matching Argo Rollouts' own behavior of skipping steps on the initial revision.

Only Rollouts using a watched strategy are judged.

### Application health

> Available since app version 0.3.0.

The gate holds no credentials for other clusters and asks for none. The Application in the admission request already carries its health and the list of Rollouts it manages. An Application without Rollouts passes whatever its health.

| Health | Sync |
| --- | --- |
| `Suspended`, `Progressing` | Blocked, an update is paused or running |
| `Healthy`, `Missing` | Allowed |
| `Degraded` | Allowed. An aborted update looks the same as an outage, and the sync may be the fix |
| `Unknown` | Follows `canaryGate.onError` |

Health is coarser than Rollout status:

- Another resource, or a first deploy, can make the Application `Progressing` and block a sync that would do no harm.
- It does not tell strategies apart, so blue-green updates are blocked too.
- It lags by the time Argo CD takes to refresh the Application.

## Exemptions

Some syncs are exempt from the check altogether, auto-sync among them by default. See [Configuration](configuration.md#exemptions).

## Kubernetes Events

The error toast reaches one person once. Every blocked or warned verdict is therefore also recorded as a [Kubernetes Event](https://kubernetes.io/docs/reference/kubernetes-api/cluster-resources/event-v1/) on the Application, so describing it later still answers why it did not deploy:

```bash
kubectl -n argocd describe application prd-payment-api
```

That Event is the only thing the gate writes to the cluster.

## Conclusion

Every sync path goes through admission, so one webhook covers them all. The gate blocks a sync while a Rollout is mid-update, read from the Rollout itself in its own cluster and from Application health elsewhere, and the reason stays on the Application as an Event.
