# Development

Needs the Rust toolchain in `rust-version` of [Cargo.toml](../Cargo.toml).

| Command | Action |
|---------|--------|
| `make build` | Debug build |
| `make release` | Optimized build in `target/release/ij` |
| `make dev` | Run with debug logs |
| `make test` | Unit tests |
| `make lint`, `make fmt` | clippy and rustfmt |
| `make coverage` | Coverage report, the release needs 70% |

The tests call no AWS API. The session itself needs a real instance: check a shell, a window resize, `Ctrl+C`, `Enter ~ .`, and a tunnel before a release that touches `src/session`.

## Releasing

A push to main that changes `version` in Cargo.toml builds all four binaries and commits them to `dist/<version>/`. Add the version to the [changelog](../CHANGELOG.md) in the same commit. The release stops on a failing test or any CRITICAL, HIGH, or MEDIUM vulnerability.

## Conclusion

Run the tests, try a real session, then bump the version to release.
