# How it works

Why the gate sits in admission, and how it decides whether a sync may proceed.

## Why a webhook

A sync is a write that sets the Application's `operation` field, and [admission](https://kubernetes.io/docs/reference/access-authn-authz/extensible-admission-controllers/) is the one place every path takes: the UI Sync button, [`argocd app sync`](https://argo-cd.readthedocs.io/en/stable/user-guide/commands/argocd_app_sync/), and the [REST API](https://argo-cd.readthedocs.io/en/stable/developer-guide/api-docs/) all pass through it. Argo CD renders the denial verbatim in its error toast.

## What it checks

On each new sync operation, the gate lists the Rollouts carrying the Application's tracking label (`argocd.argoproj.io/instance=<app>`) in the Application's destination namespace. An Application without a destination namespace is searched cluster-wide. A Rollout counts as mid-update when any of these hold:

| Signal | Meaning |
| --- | --- |
| `status.stableRS != status.currentPodHash` | Traffic is split between two revisions |
| `status.pauseConditions` non-empty | The canary is waiting at a pause step or for manual promotion |
| `status.abort: true` | The update is rolling back to stable and has not arrived |

A first deploy carries no stable hash and passes, matching Argo Rollouts' own behavior of skipping steps on the initial revision.

Only Rollouts using a watched strategy are judged, and some syncs are exempt from the check altogether. See [Configuration](configuration.md) for both.

## Kubernetes Events

The error toast reaches one person once. Every blocked or warned verdict is therefore also recorded as a [Kubernetes Event](https://kubernetes.io/docs/reference/kubernetes-api/cluster-resources/event-v1/) on the Application, so describing it later still answers why it did not deploy:

```bash
kubectl -n argocd describe application prd-payment-api
```

That Event is the only thing the gate writes to the cluster.

## Conclusion

Every sync path goes through admission, so one webhook covers them all. The gate blocks a sync while a watched Rollout is mid-update, and the reason stays on the Application as an Event.
