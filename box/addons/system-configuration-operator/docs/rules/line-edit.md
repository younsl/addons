# lineEdit rule

Replaces the first match of a regular expression on every line of an existing file. Shared behavior is in [Rules](../rules.md).

```yaml
rules:
  - name: require-wheel-for-su
    lineEdit:
      path: /etc/pam.d/su
      pattern: '^#(auth\s*required\s*pam_wheel.so use_uid)'
      replacement: $1
```

## Fields

| Field | Required | Description |
| --- | --- | --- |
| `path` | yes | Absolute path, without wildcards |
| `pattern` | yes | [Rust regex](https://docs.rs/regex/latest/regex/#syntax), up to 1024 characters |
| `replacement` | yes | Up to 1024 characters |

## Patterns

- `$1` or `${1}` insert a capture group. Write `${1}` when a letter, digit, or underscore follows, and `$$` for a dollar sign.
- Backreferences and lookaround are not supported.
- Use single quotes in YAML.
- A second run must change nothing. `^Port 22` replaced by `Port 2222` matches its own result and grows on every run. `^Port 22$` is stable.

## Behavior

- A line is never added. When no line matches, the rule is `unchanged`, even if the setting is missing. Use a [file rule](file.md) with a drop-in file instead.
- A line is never removed. An empty replacement leaves an empty line.
- A service does not reload by itself. Add a [script rule](script.md) when it has to.

## Outcomes

- `skipped`: the file does not exist.
- `failed`: the file is not UTF-8 text, or cannot be read or written.

## Conclusion

Keep the pattern stable. The rule corrects lines but never adds them.
