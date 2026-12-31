# Configuration

The gate policy lives under `canaryGate` in the chart values. The chart mounts it as the gate's config file, and [config.example.yaml](../config.example.yaml) shows the same keys with their defaults for a local run.

## Mode

`canaryGate.mode` decides what happens to a sync that lands mid-canary.

- `enforce` (default) denies the sync.
- `warn` lets the sync through with a warning, for observing the blast radius before enforcing.

To roll the gate out gradually, start with `warn`, watch `argocd_canary_gate_decisions_total{code="CanaryInProgress"}`, then switch to `enforce`.

## Watched strategies

`canaryGate.rollouts.strategies` lists the Rollout strategies the gate judges. The default is `canary`, and `blueGreen` is opt-in. A Rollout using any other strategy never affects the verdict, and the [UI extension](ui-extension.md) lists it as not watched.

This applies to the cluster the gate runs in. Elsewhere the gate goes by [Application health](how-it-works.md#application-health), which does not name a strategy.

## Local cluster names

> Available since app version 0.3.0.

The gate reads Rollouts directly when the Application deploys to `https://kubernetes.default.svc` or to a cluster named in `canaryGate.argocd.localClusterNames`, by default `in-cluster`. Add the name if Argo CD knows that cluster by another one.

## Exemptions

Exemptions mirror how Argo CD itself operates. Denying a reconcile loop only produces retries, so the first two are on by default.

| Key under `canaryGate.exempt` | Exempts |
| --- | --- |
| `usernames` | Syncs written by the listed principals, by default the Argo CD application controller |
| `automated` | Operations Argo CD marks as automated (auto-sync) |
| `annotation` | An Application carrying this annotation set to `"true"`, by default `canary-gate.younsl.github.io/skip` |

To let one Application bypass the gate:

```bash
kubectl -n argocd annotate application <app> canary-gate.younsl.github.io/skip=true
```

The annotation stays in effect until it is removed.

## Lookup errors

`canaryGate.onError` decides the verdict when the state of the Rollouts cannot be read. See [Failure modes](failure-modes.md).

## Conclusion

The defaults enforce the gate on canary Rollouts and leave auto-sync alone. Start with `warn` to measure the impact, then switch to `enforce`, and keep the skip annotation for exceptions.
