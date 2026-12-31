# UI extension

An optional Argo CD UI extension that shows the gate verdict in the Application status panel. It only renders. The webhook enforces.

## Tile

![CANARY GATE tile in the Application status panel](assets/ui-tile.png)

| Label | Sync |
| --- | --- |
| `Canary running`, `Blue-green running`, `Rollouts running` | Denied, or allowed with a warning when marked `(warn)` |
| `Progressing`, `Suspended` | Same, for an Application on another cluster whose Rollouts are not what is in progress |
| `Ready` | Allowed, no update is in progress |
| `Not watched` | Allowed, no Rollout uses a strategy in `canaryGate.rollouts.strategies` |
| `Not applicable` | Allowed, the Application manages no Rollout. STRATEGY shows how its workloads update, such as `Rolling update` |
| `Exempt` | Allowed by the skip annotation |
| `Unknown` | The state of the Rollouts could not be read, so `canaryGate.onError` decides |

For an Application on another cluster, the browser reads the strategy and step from Argo CD with the permissions of whoever is looking. The verdict still comes from the gate, which goes by [Application health](how-it-works.md#application-health).

## Flyout

Click the tile label to open it.

![Flyout with the verdict message and the Rollout table](assets/ui-flyout.png)

Duration is the time in the current state. Argo Rollouts records no start time per step, so a running step counts from the last pause or the start of the update.

## Wiring

argocd-server needs four pieces:

- `ARGOCD_SERVER_ENABLE_PROXY_EXTENSION=true`
- An `extension.config` entry in argocd-cm registering the `canary-gate` backend
- An Argo CD RBAC policy allowing `invoke` on the `canary-gate` extension, without which the tile renders an error instead of a verdict
- The [argocd-extension-installer](https://github.com/argoproj-labs/argocd-extension-installer) init container, with `EXTENSION_URL` pointing at `/api/v1/extension.tar` on the gate

[argocd-values.yaml](../scripts/e2e/argocd-values.yaml) and [argocd-extension.yaml](../scripts/e2e/argocd-extension.yaml) carry a working example.

The script is embedded in the gate binary, so the panel and the API it calls are always the same build. Install the gate before adding the init container, because argocd-server cannot start until the gate serves the script.

## Verdict API

`GET /api/v1/gate?app=<name>` on the admin port returns the same verdict without syncing anything:

```bash
kubectl -n argocd port-forward svc/argocd-canary-gate 8080
curl -s 'localhost:8080/api/v1/gate?app=<name>'
```

## Conclusion

The tile shows the verdict and the deployment strategy before anyone presses Sync, and the webhook enforces it either way. Install the gate first, then wire the four pieces into argocd-server.
