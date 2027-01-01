# AMI Cleanup

Finds AMIs your account owns but nothing uses, and deregisters the selected ones together with their EBS snapshots. Open it from the tab menu or directly:

```bash
ij ami-cleanup                                    # choose the profile on screen
ij ami-cleanup --profile shared --min-age-days 90
ij ami-cleanup --profile shared --consumer-profile dev --consumer-profile prod
```

| Flag | Default | Description |
|------|---------|-------------|
| `--profile` | asked on screen | Profile of the account that owns the AMIs |
| `--region`, `-r` | all enabled regions | Region to scan, repeatable |
| `--min-age-days` | 0 | List only AMIs older than this many days |
| `--consumer-profile` | none | Another account to check for usage, repeatable |

## What counts as used

An AMI is left out when any of these refer to it, in the owner account or in a consumer account:

- An EC2 instance in any state except terminated
- The latest or the default version of a launch template
- An Auto Scaling group, through its launch configuration or an override in its mixed instances policy

AMIs managed by AWS Backup or Data Lifecycle Manager are never listed. An AMI shared with other accounts is marked as shared.

An AMI can still be in use although ij lists it. Check these cases before you delete:

- **Other accounts**: usage in an account you did not pass as a consumer profile is invisible.
- **Failed consumer scans**: when a consumer account cannot be read, the scan log says `FAILED` and the list is built without it.
- **Older launch template versions**: a group pinned to a version that is neither the latest nor the default is not seen. Its AMI counts as used only while an instance runs from it.

## Key bindings

| Key | Action |
|-----|--------|
| `Up` / `Down`, `k` / `j` | Move the cursor |
| `Space` | Select or clear one AMI |
| `a` | Select or clear all |
| `s` | Change the sort order |
| `g` / `G` | First or last row |
| `d`, `Enter` | Delete the selection, confirmed with `y` |
| `q`, `Esc` | Quit |

Deletion cannot be undone unless [Recycle Bin](https://docs.aws.amazon.com/ebs/latest/userguide/recycle-bin.html) retention rules cover the resources.

## Conclusion

Pass every consumer account, check the scan log for failures, and review the list before pressing `d`.
