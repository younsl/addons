# Development

This guide covers running the gateway locally against a port-forwarded kagent controller, replaying an alert by hand, and the make targets. It is for developers testing a change.

## Local run

Forward the controller port:

```bash
kubectl -n kagent port-forward svc/kagent-controller 8083:8083
```

Then start the gateway in another terminal. The target posts to the alerts-test channel:

```bash
SLACK_BOT_TOKEN=xoxb-... make run
```

## Replay an alert

```bash
curl -X POST localhost:8080/alert -H 'Content-Type: application/json' -d '{
  "groupKey": "test-1", "status": "firing", "receiver": "kagent-gateway",
  "commonLabels": {"alertname": "KubePodCrashLooping", "severity": "critical", "cluster": "prd"},
  "alerts": [{"status": "firing", "fingerprint": "fp-1",
    "labels": {"alertname": "KubePodCrashLooping", "severity": "critical", "namespace": "demo", "pod": "demo-api-0"},
    "annotations": {"summary": "pod is restarting", "description": "7 restarts in 10 minutes"}}]
}'
```

Change `groupKey` on each replay. A group that was already analysed stays deduplicated for `DEDUPE_TTL`.

## Make targets

```bash
make test        # unit and integration tests
make coverage    # cargo llvm-cov, 70% line minimum
make fmt         # rustfmt
make lint        # clippy -D warnings
make crd         # regenerate the chart CRD from the Rust types
make helm-lint   # lint the chart
make zigbuild    # static linux/amd64 + linux/arm64 binaries via cargo-zigbuild
```

## Container image

The container is `scratch` with a statically linked musl binary. The shared [release workflow](../../../../.github/workflows/_release-rust-scratch-containers.yml) builds it when the `org.opencontainers.image.version` label in the Dockerfile changes.

## Conclusion

A local run needs only a bot token and a port-forwarded controller, and a curl to `/alert` replays any payload without Alertmanager. `make fmt`, `make lint`, `make test`, and `make coverage` are the checks a change has to pass.
