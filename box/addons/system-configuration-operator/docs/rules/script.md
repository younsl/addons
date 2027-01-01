# script rule

Runs a shell script as root on the host, through the `/bin/sh` of the node. Shared behavior is in [Rules](../rules.md).

```yaml
rules:
  - name: reload-sshd
    script:
      unless: test /run/node-configuration/sshd-reloaded -nt /etc/ssh/sshd_config
      run: systemctl reload sshd && mkdir -p /run/node-configuration && touch /run/node-configuration/sshd-reloaded
```

## Enable scripts

Scripts are off by default, and script rules fail. `agent.allowScripts: true` makes the agent a privileged container in the host PID namespace. Read [Security](../security.md) first.

## Fields

| Field | Default | Description |
| --- | --- | --- |
| `run` | required | Up to 32768 characters. A non-zero exit status fails the rule |
| `unless` | none | A check that must not change the node. Exit status 0 skips `run` |
| `timeoutSeconds` | `60` | Seconds each of them may take, 1 to 600 |

## Keep it idempotent

Without `unless` the script runs on every interval and is always `changed`, or `pending` in a dry run. A dry run executes `unless` only.

## Behavior

- It starts in `/` with only `PATH`, `HOME=/root`, and `LANG=C` set.
- The memory limit of the agent applies to it.
- Only the last 300 characters of the error output are reported, on failure.
- A timeout kills the shell, but not the background processes it started.

## Outcomes

- `failed`: scripts are off, the timeout hit, or `run` exited with another status.
- Never `skipped`.

## Conclusion

Use a script only when no other action fits, and give it an `unless` check.
