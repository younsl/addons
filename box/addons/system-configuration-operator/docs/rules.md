# Rules

A rule is one named action on the node OS. `spec.rules` of a [NodeConfiguration](nodeconfiguration-spec.md) is a flat list of them. Five actions are available, each with its own page.

| Action | Does | Like |
| --- | --- | --- |
| [fileMode](rules/file-mode.md) | Sets or clears permission bits of existing files | `chmod` |
| [loginShell](rules/login-shell.md) | Sets the login shell of local accounts | `usermod -s` |
| [lineEdit](rules/line-edit.md) | Replaces a pattern on every line of an existing file | `sed -i` |
| [file](rules/file.md) | Writes a file with exactly the given content | `cat > file` |
| [script](rules/script.md) | Runs a shell script on the host, off by default | `sh -c` |

The first four are declarative: the agent compares before it writes, so a node already in line is left untouched and a dry run can report the difference. Each is implemented in Rust against the host mount, because the image holds no shell or tools.

## Anatomy

Every rule has a `name`, exactly one action (`fileMode`, `loginShell`, `lineEdit`, `file`, or `script`), and an optional [failurePolicy](#failure-policy). The rules run in list order on every run, and a failed rule does not stop the ones after it.

```yaml
rules:
  - name: drop-setuid
    fileMode:
      paths: [/usr/bin/newgrp, /usr/sbin/unix_chkpwd]
      clear: "4000"
  - name: deny-root-login
    lineEdit:
      path: /etc/ssh/sshd_config
      pattern: '^#?PermitRootLogin .*'
      replacement: PermitRootLogin no
```

The name is a lowercase DNS label of at most 63 characters, unique inside the resource. It identifies the rule in the agent log and in the status of a node that fails it, such as `rule deny-root-login failed, lineEdit /etc/ssh/sshd_config, permission denied`. A list holds at most 256 rules.

## Outcomes

Every rule reports one outcome per node and run, see [Status](how-it-works.md#status).

- `unchanged`: the node was already in line.
- `changed`: the rule corrected the node in this run.
- `pending`: a dry run found a difference and left it.
- `skipped`: the target does not exist on the node, such as a missing file or account.
- `failed`: the rule could not be applied. The agent retries after 60 seconds, unless the failure is ignored.

## Failure policy

`failurePolicy` says what a failure of the rule means for the node, with the same two values as the failure policy of a Kubernetes admission webhook or a Kyverno policy.

| Value | A failed rule |
| --- | --- |
| `Fail` (default) | Leaves the node not configured. The rollout stops there, lower priorities of the group wait, and the agent retries after 60 seconds |
| `Ignore` | Is reported and nothing else. The node counts as configured, the rollout moves on, and the rule runs again on the next interval |

```yaml
rules:
  - name: deny-root-login
    lineEdit:
      path: /etc/ssh/sshd_config
      pattern: '^#?PermitRootLogin .*'
      replacement: PermitRootLogin no
  - name: reload-sshd
    failurePolicy: Ignore
    script:
      run: systemctl reload sshd
```

Use `Ignore` for a rule that is nice to have, such as a tuning step that not every AMI supports. An ignored failure stays visible:

- The rule keeps the outcome `failed` in the binding and in `status.rules` of the NodeConfiguration.
- The binding stays `ready` with `failedRules: 0`, and its message reads `rule reload-sshd failed and was ignored, script run, exit code 1`. A failure that is not ignored takes the message first.
- The agent logs `Rule failed, ignored` as a warning.
- `failedNodes` and the metric `node_configuration_agent_last_run_failed_rules` leave it out. The counter `node_configuration_agent_rule_outcomes_total` counts it under `failed`.

A rule the schema or the controller rejects, such as an invalid regular expression, is an invalid spec whatever its policy. A missing target is `skipped` and never a failure.

## Writes

`loginShell`, `lineEdit`, and `file` write a temporary file next to the target and rename it over the original, so a reader never sees half a file. The owner is kept, and so is the mode, which only a `file` rule sets itself. ACLs, extended attributes, and hard links of the original are not kept.

Two rules that want different values for the same target correct each other on every run, and both report `changed`. Keep one rule per setting.

## Symbolic links

A path is resolved inside the host root, so a link never leads out of it. A link is followed only when root owns it. One that another account created fails the rule, because it could redirect the write to any file on the node. The `file` action replaces a link at its path instead of following it.

## Conclusion

Four declarative actions cover permissions, accounts, line edits, and whole files, and each one is safe to repeat on every interval. Reach for `script` only when none of them fits, and give it an `unless` check so it stays as quiet as the others.
