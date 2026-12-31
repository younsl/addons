# UI extension

An optional Argo CD UI extension renders the verdict as a CANARY GATE tile in the Application status panel. The tile only renders. Enforcement is the webhook's, on every path, with or without the tile.

## Tile

The tile uses Argo CD's own panel classes, so it sits indistinguishably next to SYNC STATUS and HEALTH. Clicking it opens a flyout with the full message and a table of every Rollout with its strategy, whether the gate watches it, its phase, and its state.

![CANARY GATE tile in the Application status panel](assets/ui-tile.png)

![Flyout with the verdict message and the Rollout table](assets/ui-flyout.png)

| Label | Meaning |
| --- | --- |
| `Ready` | Every watched Rollout is settled |
| `Canary running` | A sync would be denied. Shown in red with the strategy and the current step |
| `Blue-green running` | The same, for a Rollout using the blueGreen strategy |
| `Rollouts running` | The same, for in-progress Rollouts using different strategies |
| `... running (warn)` | An update is in progress, but `warn` mode lets the sync through |
| `Not watched` | The Application manages Rollouts, but none uses a watched strategy |
| `No rollouts` | The Application manages no Rollout |
| `Exempt` | The Application carries the skip annotation |
| `Unknown` | The Rollout list failed |

### Strategy and state

Two rows sit under the label. Rollout names are in the flyout.

- STRATEGY is the deployment strategy, `Canary` or `Blue-green`, read from `spec.strategy` on each Rollout.
- STATE is where the update stands, such as `paused at step 1/4`, or how many Rollouts are in progress when there are several.

A Rollout whose strategy is outside `canaryGate.rollouts.strategies` never affects the verdict, and the flyout marks it as not watched. An exempt Application shows no strategy, because its Rollouts are not looked up.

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

Each entry in `rollouts` carries `strategy` (`canary`, `blueGreen`, or empty) and `watched`.

## Conclusion

The tile shows the verdict and the deployment strategy before anyone presses Sync, and the webhook enforces it either way. Install the gate first, then wire the four pieces into argocd-server.
