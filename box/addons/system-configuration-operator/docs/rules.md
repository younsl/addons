# Rules

A rule is one named action in `spec.rules` of a [NodeConfiguration](nodeconfiguration-spec.md).

| Action | Does | Like |
| --- | --- | --- |
| [fileMode](rules/file-mode.md) | Sets or clears permission bits of existing files | `chmod` |
| [loginShell](rules/login-shell.md) | Sets the login shell of local accounts | `usermod -s` |
| [lineEdit](rules/line-edit.md) | Replaces a pattern on every line of an existing file | `sed -i` |
| [file](rules/file.md) | Writes a file with exactly the given content | `cat > file` |
| [script](rules/script.md) | Runs a shell script on the host, off by default | `sh -c` |

## Anatomy

Every rule has a `name`, exactly one action, and an optional [failurePolicy](#failure-policy). The name is a lowercase DNS label of at most 63 characters, unique inside the resource. A list holds at most 256 rules. They run in list order, and a failed rule does not stop the ones after it.

## Outcomes

Every rule reports one outcome per node and run, see [Status](how-it-works.md#status).

<p align="center"><a href="assets/rule-run.svg"><img src="assets/rule-run.png" alt="A rule checks the node first and reports one outcome" width="760"></a></p>

The outcomes are `unchanged` (already in line), `changed` (corrected), `pending` (a dry run found a difference), `skipped` (no such target, never a failure), and `failed`.

## Failure policy

| Value | A failed rule |
| --- | --- |
| `Fail` (default) | Leaves the node not configured. The rollout stops there, lower priorities of the group wait, and the agent retries after 60 seconds |
| `Ignore` | Is only reported. The node counts as configured, and the rule runs again on the next interval |

An ignored failure stays `failed` in `status.rules` and in the counter `node_configuration_agent_rule_outcomes_total`. `failedNodes` and `node_configuration_agent_last_run_failed_rules` leave it out. An invalid rule is an invalid spec whatever its policy.

## Writes

`loginShell`, `lineEdit`, and `file` write a temporary file and rename it over the original. Owner and mode are kept, except that `file` sets the mode. ACLs, extended attributes, and hard links are not kept.

Keep one rule per setting, because two that disagree correct each other on every run.

## Symbolic links

A link never leads out of the host root and is followed only when root owns it. A link of another account fails the rule. `file` replaces a link instead of following it.

## Conclusion

Use `script` only when no declarative action fits, with an `unless` check.
