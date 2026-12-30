# Team

A Team resource creates a team and keeps its settings, maintainers, and members equal to the spec. Logins not listed are removed. See [team.yaml](../examples/team.yaml) and [nested-team.yaml](../examples/nested-team.yaml).

## Behavior

- The team name is `spec.name`, else `metadata.name`. The operator looks the team up by the slug it recorded in `status.slug`, then by the slug derived from the name, then by name, and creates it when none matches. An existing team is adopted.
- `description` and `notificationSetting` are left as they are on GitHub when unset. `parentTeam` unset makes the team top level.
- A login that is not an organization member is added as an organization member first, so the team never depends on an invitation.
- A login listed in both maintainers and members is a maintainer. CEL rejects exact duplicates across the two lists.
- `deletionPolicy: Orphan` (default) keeps the team when the resource is deleted. `Delete` deletes it through a finalizer.

## Deleting a Team

| `deletionPolicy` | Team on GHES | Maintainers and members |
| --- | --- | --- |
| `Orphan` (default) | Kept | Kept |
| `Delete` | Deleted | Gone with the team |

- Only the team recorded in `status.slug` is deleted. A resource without one, such as a duplicate that lost a conflict, deletes nothing.
- Users the operator made organization members to join the team stay in the organization.
- A team that is already gone counts as deleted. Any other error keeps the finalizer and the resource stays `Terminating` until a retry succeeds.
- A team granted an organization role and then deleted loses that grant on GHES. While `spec.organizationRoles` still lists it, the Organization reports `@<org>/<slug>` in `status.failedUsers`. Remove it from the spec or recreate the team.

The finalizer needs a running operator. Delete Team resources before uninstalling the chart, or they stay `Terminating`. To release a stuck resource without touching GHES, remove the finalizer:

```bash
kubectl patch teams.ghes-site-admin-operator.sh <name> --type=json \
  -p='[{"op":"remove","path":"/metadata/finalizers"}]'
```

## Conclusion

A Team resource owns its team's settings, maintainers, and members, and removes every login it does not list. With the default `Orphan` policy, deleting the resource keeps the team on GHES.
