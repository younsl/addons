# Configuration

Settings come from flags, then the config file, then defaults. Profile selection has its own order, see [Authentication](authentication.md#profile-selection).

## Flags

| Flag | Env | Default | Description |
|------|-----|---------|-------------|
| `--profile`, `-p` | `AWS_PROFILE` | default profile | AWS profile |
| `--region`, `-r` | `AWS_REGION` | all 22 regions | Scan one region only |
| `--tag-filter`, `-t` | | none | `Key=Value`, repeatable |
| `--running-only` | | true | List running instances only |
| `--forward`, `-L` | | none | [Port forwarding](port-forwarding.md) spec |
| `--shell-commands`, `-s` | | none | Command to run on connect, repeatable |
| `--aws-config-file` | `AWS_CONFIG_FILE` | `~/.aws/config` | AWS config file path |
| `--log-level` | `IJ_LOG_LEVEL` | info | trace, debug, info, warn, or error |

## Config file

`ij init` writes `~/.config/ij/config.yaml` interactively. `XDG_CONFIG_HOME` moves it.

```yaml
aws_profile: prod
scan_regions:
  - ap-northeast-2
  - us-east-1
tag_filters:
  - Environment=production
running_only: true
log_level: info
shell_commands:
  enabled: true
  commands:
    - "uptime"
    - "bash"
```

- An empty `scan_regions` scans all 22 regions. Listing the ones you use makes the start faster.
- `shell_commands` applies only when `enabled` is true, and `-s` replaces the list. End it with a shell, or the session closes when the commands finish.

## Conclusion

Run `ij init` once, list your regions, and override per run with flags.
