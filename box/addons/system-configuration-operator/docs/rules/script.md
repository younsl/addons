# script rule

Runs a shell script as root inside the host root filesystem, through the `/bin/sh` of the node. Use it for what the other actions cannot express, such as reloading a service. Shared behavior such as outcomes and the failure policy is in [Rules](../rules.md).

```yaml
rules:
  - name: deny-root-login
    lineEdit:
      path: /etc/ssh/sshd_config
      pattern: '^#?PermitRootLogin .*'
      replacement: PermitRootLogin no
  - name: reload-sshd
    script:
      unless: test /run/node-configuration/sshd-reloaded -nt /etc/ssh/sshd_config
      run: systemctl reload sshd && mkdir -p /run/node-configuration && touch /run/node-configuration/sshd-reloaded
```

## Enable scripts

Scripts are off by default. The chart value `agent.allowScripts` turns them on, and it makes the agent a privileged container in the host PID namespace. Read [Security](../security.md) first.

```yaml
agent:
  allowScripts: true
```

While it is off, a script rule fails and the other rules still run.

## Fields

| Field | Default | Description |
| --- | --- | --- |
| `run` | required | The script, up to 32768 characters. A non-zero exit status fails the rule |
| `unless` | none | A check that must not change the node. Exit status 0 means the node is in line and `run` is skipped |
| `timeoutSeconds` | `60` | Seconds each of `unless` and `run` may take, 1 to 600 |

## Keep it idempotent

The agent cannot see what a script changed, so `unless` is what keeps a configured node alone.

- Without `unless` the script runs on every interval and is reported as `changed` every time.
- A dry run executes `unless` only. A failing check is reported as `pending`, and a script without `unless` is always `pending`.

## Behavior

- The script starts in `/` with an empty environment except `PATH`, `HOME=/root`, and `LANG=C`. Standard input is empty.
- It depends on the shell and tools of the node OS. The schema cannot check it, so a typo shows up as a failed rule on the node.
- It runs in the agent container, so the memory limit of the agent applies to it.
- Standard output is dropped. The last 300 characters of the error output are reported when the script fails.
- When the timeout hits, the shell is killed. Processes it started in the background are not.

## Outcomes

- `unchanged`: `unless` exited with 0.
- `changed`: `run` exited with 0.
- `pending`: a dry run would execute `run`.
- `failed`: scripts are off, the timeout hit, or `run` exited with another status. The message holds it, such as `script run, exit code 1`.

This rule is never `skipped`.

## Conclusion

Reach for a script only when no declarative action fits, and give it an `unless` check so it stays as quiet as the others.
