# Changelog

Notable changes to the vlt CLI (the release binaries), newest first. Entries are headed by the version and its release date (KST).

## 0.1.1 (2026-11-12)

The first build changed only test code. The binaries were rebuilt at the same version on 2026-12-28 with every change below, so check that `vlt --version` prints `vlt 0.1.1`. The first build has no such flag.

### Added

- `vlt add`, `list`, `get`, `edit`, and `rm` manage items from the command line. They reuse the session cache and ask for the master password only when it has expired.
- Item passwords come from a hidden prompt, `--password-stdin`, or `--generate`. They are never accepted as arguments, because arguments leak into shell history and the process list.
- `--help` and `--version` work without a real terminal.

### Fixed

- A process that loaded the vault before another one saved it reports an error instead of overwriting that change.

### Security

- serde_json 1.0.157 (RUSTSEC-2026-0649, 0650, 0659).
- Unsound releases of anyhow (RUSTSEC-2026-0190), lru (RUSTSEC-2026-0253), and rustix (RUSTSEC-2026-0486) are replaced.

## 0.1.0 (2026-11-12)

Initial release.

- TUI to create, search, edit, and delete items, grouped in a collapsible tree, with a password generator and clipboard copy.
- Vault file encrypted with Argon2id and ChaCha20-Poly1305, written atomically.
- Session cache encrypted with a key in the OS keyring, valid for 1 hour by default. Without a keyring it falls back to a plaintext file readable only by its owner.
- Binaries for Linux and macOS (amd64, arm64) with a `SHA256SUMS` file.
