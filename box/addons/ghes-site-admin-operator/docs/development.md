# Development

```bash
make lint test coverage   # fmt, clippy, tests, 70% line coverage
make crd                  # regenerate the chart CRDs from the Rust types
make zigbuild             # static musl binaries for amd64 and arm64
```

## Conclusion

`make lint test coverage` must pass before every commit, and `make crd` must run after every change to the CRD types.
