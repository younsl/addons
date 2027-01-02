# hyperbilling-mcp

[![Maturity](https://img.shields.io/badge/maturity-sandbox-black?style=flat-square&logo=semver&logoColor=white)](../README.md#addon-status)
[![Container](https://img.shields.io/badge/ghcr.io-hyperbilling--mcp-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/hyperbilling-mcp)
[![Helm Chart](https://img.shields.io/badge/ghcr.io-charts%2Fhyperbilling--mcp-black?style=flat-square&logo=helm&logoColor=white)](https://github.com/younsl/addons/pkgs/container/charts%2Fhyperbilling-mcp)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

A Model Context Protocol server that exposes the Megazone HyperBilling Open API as read-only tools, so an agent can answer AWS cost questions from billing data. One tool call is one HyperBilling request.

[![Architecture](docs/assets/architecture.png)](docs/assets/architecture.svg)

## Features

- **[Four read-only tools](docs/tools.md)**: Linked accounts, tag keys, custom billing queries, and seven fixed recent reports
- **[Custom queries](docs/tools.md#hyperbilling_search_billing)**: Any period, grouped by up to five dimensions including tags
- **[Caller credentials](docs/authentication.md)**: Each caller's own HyperBilling headers are forwarded, with an optional fallback credential
- **[LiteLLM ready](docs/litellm.md)**: Register once on a LiteLLM proxy and serve every model and client behind it

## Quick start

The recommended way to install on Kubernetes is the Helm chart, published as an [OCI](https://opencontainers.org/) artifact on GHCR.

```console
helm install hyperbilling-mcp oci://ghcr.io/younsl/charts/hyperbilling-mcp \
  --namespace kagent \
  --set hyperbilling.clientId=user@example.com \
  --set hyperbilling.existingSecret=hyperbilling-mcp
```

The MCP endpoint is `http://hyperbilling-mcp.<namespace>:8080/mcp`, and the server documents itself at `/docs` in English and Korean.

## Documentation

- [Tools](docs/tools.md)
- [Authentication](docs/authentication.md)
- [Installation](docs/installation.md)
- [Configuration](docs/configuration.md)
- [LiteLLM](docs/litellm.md)
- [Documentation page](docs/documentation-page.md)
- [Metrics](docs/metrics.md)
- [Development](docs/development.md)
- [Releasing](docs/releasing.md)
- [Chart values](charts/hyperbilling-mcp/README.md)
- [Changelog](CHANGELOG.md)

## License

Apache License 2.0. See [LICENSE](../../../LICENSE).

This is an unofficial tool, not affiliated with or endorsed by MegazoneCloud. HyperBilling and its logo are trademarks of their owner, used here only to name the service the tools call.
