# EC2 Connect

Scans regions in parallel, lists the instances in a fuzzy-search picker, and opens an SSM shell on the one you select.

```bash
ij prod                        # AWS profile
ij -r ap-northeast-2 prod      # one region, faster
ij -t Environment=production   # filter by tag
```

Only running instances are listed by default. Use `--running-only=false` to see stopped ones too. Press `Tab` to switch to [AMI cleanup](ami-cleanup.md) or [ASG scaling](asg-scaling.md).

## Key bindings

| Key | Action |
|-----|--------|
| Type text | Filter the list |
| `Up` / `Down`, `Ctrl+P` / `Ctrl+N` | Move the selection |
| `Left` / `Right`, `Page Up` / `Page Down` | Move by 10 rows |
| `Home` / `End` | First or last row |
| `Enter` | Connect |
| `Ctrl+B` | Start (boot) the instance |
| `Ctrl+S` | Stop the instance |
| `Backspace`, `Ctrl+U` | Delete one character, clear the query |
| `Tab` | Open the tab menu |
| `Esc`, `Ctrl+C` | Quit |

Start and stop open a confirmation. `y` or `Enter` proceeds, `n` or `Esc` cancels.

## Commands on connect

`-s` runs a command when the session opens. Repeat it for several commands, which are joined with a semicolon. The config file can hold a default list, see [Configuration](configuration.md#config-file).

```bash
ij -s "cd /var/log" -s "bash" prod
```

## Escape sequence

`Enter ~ .` disconnects a session that no longer responds, as in SSH. `Ctrl+C` and `Ctrl+Z` go to the remote shell.

ij then ends the session on AWS with the TerminateSession API. Without that call the session stays open until its idle timeout. The call gives up after a few seconds on a dead network, and ij prints why the session stays open.

## Conclusion

Type to filter, press `Enter` to connect, and use `Enter ~ .` when the session hangs.
