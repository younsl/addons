# fileMode rule

Sets or clears permission bits of existing files and directories, like `chmod`. Shared behavior such as outcomes and the failure policy is in [Rules](../rules.md).

```yaml
rules:
  - name: restrict-shell-profiles
    fileMode:
      paths:
        - /root/.bash*
        - /root/.cshrc
      mode: "0640"
  - name: drop-setuid
    fileMode:
      paths: [/usr/bin/newgrp, /usr/sbin/unix_chkpwd]
      clear: "4000"
```

## Fields

| Field | Required | Description |
| --- | --- | --- |
| `paths` | yes | 1 to 64 absolute paths. The last segment may hold `*` and `?` |
| `mode` | one of the two | The exact octal mode to set, such as `0640` or `4750` |
| `clear` | one of the two | Octal bits to remove from the current mode, all others kept |

Quote the octal values. Unquoted, YAML reads them as numbers and the API server rejects the resource.

## From chmod

| Shell | Rule |
| --- | --- |
| `chmod 640 /root/.bash*` | `mode: "0640"` |
| `chmod 4750 /usr/bin/su` | `mode: "4750"` |
| `chmod u-s /usr/bin/newgrp` | `clear: "4000"` |
| `chmod o-x /usr/bin/gcc` | `clear: "0001"` |

There is no field that adds bits. Set the full `mode` instead.

## Behavior

- `mode` covers the setuid, setgid, and sticky bits too, so `0755` and `755` both remove them.
- Only the mode changes. Owner and content stay as they are.
- A wildcard lists one directory and never descends. It matches hidden names and directories as well, so `/root/*` with `0640` also takes the execute bit from the directories there.
- A symbolic link is followed and the mode of its target changes, see [Symbolic links](../rules.md#symbolic-links).

## Outcomes

Each path is checked on its own, and the rule reports the most severe result.

- `changed` or `pending`: the mode differed. The message names both, such as `fileMode /usr/bin/su, 4755 to 4750`.
- `skipped`: the path does not exist, or the wildcard matches nothing.
- `failed`: the path is neither a regular file nor a directory, or its link is not trusted.

## Conclusion

Use `mode` when the exact permissions matter and `clear` when only one bit is a problem. Missing paths are skipped, so one rule can cover several AMIs.
