# vlt

[![App version](https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fyounsl%2Faddons%2Fmain%2Fbox%2Fcli%2Fvlt%2FCargo.toml&query=%24.package.version&prefix=v&label=app%20version&style=flat-square&color=black)](https://github.com/younsl/addons/tree/main/box/cli/vlt/dist)

Local-first password manager with a TUI and a CLI. Black/white with a yellow accent.

```bash
make release    # target/release/vlt
make install    # ~/.cargo/bin/vlt
vlt             # launch the TUI (real terminal required)
```

## Commands

> Available since app version 0.1.1.

| command | action |
|---------|--------|
| `vlt add <title>` | Add an item with `--username`, `--url`, `--group`, `--notes` |
| `vlt list [query]` | List items without passwords |
| `vlt get <item>` | Show an item, or print only its password with `--password` |
| `vlt edit <item>` | Change only the given fields |
| `vlt rm <item>` | Delete an item after confirmation, or at once with `--yes` |

```bash
vlt add "Example" -u octo --url https://example.com -g work/dev
vlt edit example --generate
vlt get example --password
```

- An item is named by its id, a unique id prefix, or its exact title in any case.
- `add` asks for the password on the terminal. `edit` does so with `--password`. Both also take `--password-stdin` or `--generate`. A password is never accepted as an argument, because arguments leak into shell history and the process list.
- Commands reuse the session cache below and ask for the master password only when it has expired.
- A process that loaded the vault before another one saved it cannot overwrite that change. It reports an error, and restarting it reloads the vault.

## Storage

- Vault: `$XDG_DATA_HOME/vlt/vault.json`: Argon2id + ChaCha20-Poly1305, atomic writes. Override with `VLT_VAULT_PATH`.
- Session cache: `$XDG_CACHE_HOME/vlt/session.json`: encrypted with a per-machine wrap key in the OS keyring (Keychain / Secret Service / Cred Manager). Default TTL 1h, override with `VLT_SESSION_TTL_SECONDS`.

## Keymaps

| screen | keys |
|--------|------|
| list | `↵` open, `n` new, `e` edit, `d` delete, `c`/`y` copy pw/user, `:` search, `←`/`→` collapse/expand, `L` lock, `?` help, `q` quit |
| detail | `r` reveal, `c`/`y`/`u` copy pw/user/url, `gx` open url, `1..9` copy link N, `g1..g9` open link N, `e` edit, `d` delete, `q` back |
| form | `Tab`/`↓↑` navigate, `Ctrl+S` save, `Ctrl+N` add link, `Ctrl+X` delete focused link, `Ctrl+G` generate, `Ctrl+R` reveal, `Esc` cancel |
| generator | `+/-` length, `s` symbols, `n` numbers, `g`/`↵` regen, `c`/`y` copy, `q` back |

## License

This project is licensed under the Apache License 2.0. See the [LICENSE](../../../LICENSE) file for details.

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
