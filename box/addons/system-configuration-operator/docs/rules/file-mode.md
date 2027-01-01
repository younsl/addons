# fileMode rule

Sets or clears permission bits of existing files and directories. Shared behavior is in [Rules](../rules.md).

```yaml
rules:
  - name: restrict-shell-profiles
    fileMode:
      paths: [/root/.bash*, /root/.cshrc]
      mode: "0640"
```

## Fields

| Field | Required | Description |
| --- | --- | --- |
| `paths` | yes | 1 to 64 absolute paths. The last segment may hold `*` and `?` |
| `mode` | one of the two | The exact octal mode to set |
| `clear` | one of the two | Octal bits to remove, all others kept |

Quote the octal values, or the API server rejects the resource.

## From chmod

`chmod 4750` is `mode: "4750"`, and `chmod u-s` is `clear: "4000"`. No field adds bits, so set the full `mode` instead.

## Behavior

- `mode` covers setuid, setgid, and sticky too, so `0755` removes them.
- A wildcard never descends, but matches hidden names and directories. `/root/*` with `0640` also takes the execute bit from directories.

## Outcomes

- `skipped`: the path does not exist, or the wildcard matches nothing.
- `failed`: neither a regular file nor a directory, or an untrusted [link](../rules.md#symbolic-links).

## Conclusion

Use `mode` for exact permissions and `clear` for single bits.
