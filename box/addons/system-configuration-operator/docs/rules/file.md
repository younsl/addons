# file rule

Writes a file with exactly the given content. Shared behavior is in [Rules](../rules.md).

```yaml
rules:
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
| `path` | required | Absolute path, without wildcards |
| `content` | required | The whole content, up to 64 KiB |
| `mode` | `0644` | The octal mode, quoted |

## Behavior

- Never put a credential in `content`. Anyone who can read the NodeConfiguration or its bindings can read it.
- Whatever is at the path is replaced. A symbolic link becomes a regular file.
- The directory must exist.
- An existing file keeps its owner, and a new file belongs to root.
- Removing the rule leaves the file on the node.
- All rules of a NodeConfiguration share a limit of 900 KiB.

## Outcomes

- `failed`: the directory does not exist, the path is a directory, or the file cannot be written.
- Never `skipped`, because a missing file is created.

## Conclusion

Use [lineEdit](line-edit.md) when the rest of the file belongs to the OS.
