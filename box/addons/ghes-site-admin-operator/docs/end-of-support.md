# End of support

> [!CAUTION]
> **ghes-site-admin-operator reaches end of support on January 4, 2027 at 16:00 KST (07:00 UTC). Its source code and all of its ghcr.io artifacts will be deleted at that time.**

## What is deleted

| Deleted | Location |
| --- | --- |
| Source code, docs, and examples | `box/addons/ghes-site-admin-operator` in this repository |
| Container image, every version and `latest` | `ghcr.io/younsl/ghes-site-admin-operator` |
| Helm chart, every version | `ghcr.io/younsl/charts/ghes-site-admin-operator` |

No release, bug fix, or security update follows the deletion.

## What happens to a running operator

- The operator keeps running from the image cached on its node. A pod that starts on a node without the image fails to pull it.
- Installing, upgrading, or syncing the chart from ghcr.io fails, GitOps tools included.
- Nothing on GHES or GitLab is deleted. Teams, members, roles, and repositories stay as the last pass left them.
- Without a running operator, changes made on GHES are no longer undone, and new GitLab projects and action repositories are no longer picked up.
- GitLab push mirrors that already exist keep pushing, since GitLab runs them on its own.

## Before the deletion

Do not start new deployments. Existing ones either uninstall the operator or keep it on their own copy of the artifacts.

### Uninstall

1. Delete the custom resources while the operator still runs. Team and PushMirror carry a finalizer, and without a running operator they stay `Terminating`.
2. Wait until every resource is gone, then uninstall the chart.
3. Delete the CRDs. The chart keeps them on uninstall by default (`crds.keep`).

| Resource | Effect of deleting it |
| --- | --- |
| Team | The team stays on GHES with the default `deletionPolicy: Orphan`, and is deleted with `Delete` |
| Organization | Nothing changes on GHES |
| PushMirror | Its GitLab push mirrors are removed. The GHES repositories stay with everything already pushed |
| ActionsSync | The copied repositories stay on GHES |

Deleting a PushMirror stops GitLab from pushing to GHES. Finish the migration of its projects first, or keep the mirrors as described below.

### Keep the GitLab push mirrors

To leave the mirrors in place, uninstall the chart first, then remove the finalizer from each PushMirror and delete it. GitLab keeps pushing with the token stored in each mirror, so the mirrors fail once that token expires or is revoked.

```bash
kubectl patch pushmirrors.ghes-site-admin-operator.sh <name> --type=json \
  -p='[{"op":"remove","path":"/metadata/finalizers"}]'
```

### Keep the operator on your own registry

Copy the image and the chart before the deletion with [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md), which copies every architecture, then point `image.registry` and `image.repository` at the copy.

```bash
crane copy ghcr.io/younsl/ghes-site-admin-operator:0.4.0 registry.example.com/ghes-site-admin-operator:0.4.0
crane copy ghcr.io/younsl/charts/ghes-site-admin-operator:0.4.0 registry.example.com/charts/ghes-site-admin-operator:0.4.0
```

A copy receives no fixes. Fork the source as well to patch it later, under the [Apache License 2.0](../../../../LICENSE).

## Conclusion

After January 4, 2027 at 16:00 KST, neither the source nor any ghcr.io artifact of this project is available. Uninstall the operator while it still runs, or copy the image, chart, and source before that time.
