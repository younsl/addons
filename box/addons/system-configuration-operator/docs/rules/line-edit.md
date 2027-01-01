# lineEdit rule

Replaces the first match of a regular expression on every line of an existing file, like `sed -i 's/pattern/replacement/'`. Shared behavior such as outcomes and the failure policy is in [Rules](../rules.md).

```yaml
rules:
  - name: deny-root-login
    lineEdit:
      path: /etc/ssh/sshd_config
      pattern: '^#?PermitRootLogin .*'
      replacement: PermitRootLogin no
  - name: require-wheel-for-su
    lineEdit:
      path: /etc/pam.d/su
      pattern: '^#(auth\s*required\s*pam_wheel.so use_uid)'
      replacement: $1
```

## Fields

| Field | Required | Description |
| --- | --- | --- |
| `path` | yes | Absolute path of the file, without wildcards |
| `pattern` | yes | A regular expression in the [Rust regex syntax](https://docs.rs/regex/latest/regex/#syntax), up to 1024 characters |
| `replacement` | yes | The replacement, up to 1024 characters |

## Patterns

- The pattern sees one line at a time without its line break, so `^` and `$` are the ends of the line.
- `$1` or `${1}` insert a capture group, where sed uses `\1`. Write `${1}` when a letter, digit, or underscore follows, and `$$` for a literal dollar sign.
- Backreferences and lookaround are not supported.
- Write single quotes around the pattern in YAML, so backslashes reach the agent as they are.

Write the pattern so that a second run changes nothing. `^#?PermitRootLogin .*` replaced by `PermitRootLogin no` is stable, because the new line gives the same line again. `^Port 22` replaced by `Port 2222` is not: it matches its own result and adds two more digits on every run. `^Port 22$` is stable.

## Behavior

- A line is never added. When no line matches, the rule is `unchanged`, even if the setting is missing from the file. Use a [file rule](file.md) with a drop-in file where the service reads one.
- A line is never removed. An empty replacement leaves an empty line.
- Several rules may edit the same file. They run in list order, and each sees the result of the one before.
- The file is replaced in one step and keeps its mode and owner, see [Writes](../rules.md#writes).
- A service does not reload by itself. Add a [script rule](script.md) after the edit when it has to.

## Outcomes

- `changed` or `pending`: at least one line differed. The message counts them, such as `lineEdit /etc/ssh/sshd_config, 1 lines`.
- `skipped`: the file does not exist.
- `failed`: the file is not UTF-8 text, or cannot be read or written.

An invalid regular expression is caught before the rollout: the controller reports the spec as invalid.

## Conclusion

Use this rule for one setting in a file the OS owns. Keep the pattern stable, and remember that it corrects lines but never adds them.
