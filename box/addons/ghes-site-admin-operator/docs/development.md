# Development

The operator and the console are two crates in one Cargo workspace. `crates/operator` is the binary, and `crates/ui` embeds the React bundle that `crates/ui/web` builds with Vite. The bundle must exist before any Rust build, and the Makefile rebuilds it when a web source changes.

```bash
make web                  # npm ci and build the console bundle
make lint test coverage   # fmt, clippy, tests, 70% line coverage
make crd                  # regenerate the chart CRDs from the Rust types
make zigbuild             # static musl binaries for amd64 and arm64
```

## Conclusion

`make lint test coverage` must pass before every commit, and `make crd` must run after every change to the CRD types.
