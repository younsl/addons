# loginShell rule

Sets the login shell of local accounts in `/etc/passwd`. Shared behavior is in [Rules](../rules.md).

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
| `shell` | yes | Absolute path of the shell |

## Behavior

- The shell is not checked. A path that does not exist is written anyway and locks the account out of a login.
- Accounts are never created, locked, or removed.

## Outcomes

- `skipped`: the account is not in `/etc/passwd`.
- `failed`: `/etc/passwd` is missing or cannot be read or written.

## Conclusion

Check the shell path against the AMI first, because the agent does not.
