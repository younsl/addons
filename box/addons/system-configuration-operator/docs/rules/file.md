# file rule

Writes a file with exactly the given content, like `cat > file`. Shared behavior such as outcomes and the failure policy is in [Rules](../rules.md).

```yaml
rules:
  - name: login-banner
    file:
      path: /etc/issue.net
      content: |
        WARNING: Authorized users only. All activities are monitored and recorded.
  - name: sysctl-hardening
    file:
      path: /etc/sysctl.d/90-hardening.conf
      mode: "0600"
      content: |
        net.ipv4.conf.all.accept_redirects = 0
```

## Fields

| Field | Default | Description |
| --- | --- | --- |
| `path` | required | Absolute path of the file, without wildcards |
| `content` | required | The whole file content, up to 64 KiB |
| `mode` | `0644` | The octal mode of the file, quoted |

## Behavior

- The content is written as is, with no templating. Use `|` in YAML to end the file with a line break.
- Whatever is at the path is replaced. A symbolic link becomes a regular file, and its old target is left alone.
- The directory must exist. The rule does not create it.
- Content and mode are compared on every run. An existing file keeps its owner, and a new file belongs to root.
- The file is replaced in one step, see [Writes](../rules.md#writes).
- Removing the rule leaves the file on the node.
- The content is readable by anyone who can read the NodeConfiguration or its bindings. Never put a credential in it.

All rules of one NodeConfiguration together are limited to 900 KiB, because every binding carries a copy of them.

## Outcomes

- `changed` or `pending`: the message says what differed: `created`, `content`, or the mode, such as `mode 0600 to 0644`.
- `failed`: the directory does not exist, the path is a directory, or the file cannot be written.

This rule is never `skipped`, because a missing file is what it creates.

## Conclusion

Use this rule for a file you own completely, such as a banner or a drop-in configuration. Use [lineEdit](line-edit.md) when the rest of the file belongs to the OS.
