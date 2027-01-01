# loginShell rule

Sets the login shell of local accounts in `/etc/passwd`, like `usermod -s`. Shared behavior such as outcomes and the failure policy is in [Rules](../rules.md).

```yaml
rules:
  - name: disable-system-logins
    loginShell:
      users: [sync, shutdown, halt]
      shell: /sbin/nologin
```

## Fields

| Field | Required | Description |
| --- | --- | --- |
| `users` | yes | 1 to 64 account names, lowercase, at most 32 characters each |
| `shell` | yes | Absolute path of the shell, such as `/sbin/nologin` |

## Behavior

- Only the shell field of the named accounts changes. Every other field and line stays as it is.
- The file is replaced in one step and keeps its mode and owner, see [Writes](../rules.md#writes).
- Only local accounts are covered. An account from a directory service is not in `/etc/passwd` and is skipped.
- The shell is not checked. A path that does not exist on the node is written anyway and locks the account out of a login.
- Accounts are never created, locked, or removed.

## Outcomes

Each account is checked on its own, and the rule reports the most severe result.

- `changed` or `pending`: the shell differed. The message names both, such as `loginShell sync, /bin/sync to /sbin/nologin`.
- `skipped`: the account does not exist.
- `failed`: `/etc/passwd` is missing or cannot be read or written.

## Conclusion

Use this rule to close interactive logins of system accounts. Check the shell path against the AMI first, because the agent does not.
