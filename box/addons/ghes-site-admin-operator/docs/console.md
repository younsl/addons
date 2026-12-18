# Console

The operator serves a web console on its own port (default 8081), apart from probes and metrics on 8080. It shows the sync status of every Team, Organization, PushMirror, and ActionsSync resource and queues a sync ahead of the resync interval. The pages and the API ship inside the operator binary, so there is no extra container.

```console
kubectl -n github-system port-forward deploy/ghes-site-admin-operator 8081
```

Then open `http://localhost:8081`.

## Overview

Each kind gets a card with resource counts by state and a status bar. Resources that failed or wait for users are listed under Needs attention, and the most recent passes under Recent syncs.

![Overview in the dark theme](assets/console/overview.png)

The theme follows the system setting of the browser by default and changes live with it. The switcher in the header pins light or dark instead, kept in local storage.

![Overview in the light theme](assets/console/overview-light.png)

## Team hierarchy

The Teams list is a tree of each organization's teams built from `parentTeam`. Only top-level teams show at first, and a parent row sums up its subteams with the failed, waiting, and syncing among them. A parent team no Team resource manages still gets a row so its subteams have a place.

![Teams list with collapsed parents](assets/console/teams-tree.png)

Expanded nodes are kept in the `open` query parameter, so a link opens the same tree.

![Teams list with every parent expanded](assets/console/teams-tree-expanded.png)

![Teams list in the light theme](assets/console/teams-tree-light.png)

A team page shows its path from the organization down and links to its subteams.

![Team page with its hierarchy](assets/console/team-hierarchy.png)

## Search

Search runs on the server. Plain text matches a substring of the name, target, or reason. `/pattern/` is a case-insensitive regular expression. While a search or a state filter is active, the tree expands on its own and keeps the parents of each match, marked as hidden.

![Regex search keeps the parents of each match](assets/console/teams-search-auto-expand.png)

An invalid pattern is reported under the search box.

![Invalid pattern error](assets/console/teams-search-invalid-pattern.png)

## Manual sync

Sync now on a resource, the sync icon on a list row, or Sync all on a kind queues the resources on their controller ahead of the resync interval. The button spins until the pass ends.

![Sync queued for one team](assets/console/sync-queued.png)

Sync all asks first, because every resource of the kind calls the GHES API.

![Sync all confirmation](assets/console/sync-all-modal.png)

A failed resource shows the reason and message of its Ready condition, and each failed row carries its own error.

![ActionsSync with failed repositories](assets/console/failed-actions-sync.png)

With `console.manualSync: false` the console is read-only and every sync button is locked.

![Read-only console](assets/console/read-only.png)

## Exposure

The console has no login. Keep it behind port-forward, or expose it through the chart's `httpRoute` on a Gateway that authenticates users. `POST` requests need the `X-Requested-By` header, which browsers do not send across origins without CORS, and the console allows none.

```yaml
httpRoute:
  enabled: true
  hostnames:
    - ghes-admin.example.com
  parentRefs:
    - group: gateway.networking.k8s.io
      kind: Gateway
      name: internal
      namespace: gateway-system
      sectionName: https
```

The route renders only when the cluster serves `gateway.networking.k8s.io/v1/HTTPRoute`.

## TLS

`console.tls.secretName` names a `kubernetes.io/tls` Secret. The console then serves TLS 1.3 only, offers the X25519MLKEM768 post-quantum hybrid key exchange first, and falls back to X25519. A renewed certificate, such as one cert-manager rotates, applies without a restart.

## API

The console's JSON API is documented at `/api/openapi.json`.

| Method | Path | |
| --- | --- | --- |
| `GET` | `/api/v1/info` | Version, GHES URL, and whether manual sync is on |
| `GET` | `/api/v1/resources?kind=&q=` | Status of every resource |
| `GET` | `/api/v1/resources/{kind}/{name}?q=&limit=` | One resource with its rows and spec |
| `POST` | `/api/v1/resources/{kind}/{name}/sync` | Queue one resource |
| `POST` | `/api/v1/resources/{kind}/sync` | Queue every resource of a kind |
