---
name: gateway-cutover-progress
description: Measure how much production traffic has moved from Amazon API Gateway to an in-cluster gateway such as Spring Cloud Gateway, per group and per API, as an hourly time series with a conversion rate.
when_to_use: Judging the progress of an API Gateway migration, e.g. "API Gateway 트래픽 감소 추세", "SCG 전환율", "전환 진행도 확인", "API Gateway에 남은 트래픽", "전환 그래프 그려줘", "API Gateway 제거해도 되나". Not for timeouts or latency (use api-timeout-investigation), alerts or Grafana panels (use promql-generator), or removing the API Gateway itself (use terraform-generator).
argument-hint: "[hours]"
license: Apache-2.0
compatibility: aws CLI, python3 3.9 or later, Istio request metrics in a Prometheus-compatible API at $MIMIR_URL, Chrome for the PNG
metadata:
  version: "1.0.0"
  category: analyzer
  related: diagram promql-generator writing-style
allowed-tools: Bash(aws *) Bash(kubectl get *) Bash(python3 *) Bash(open *) Read Write Edit
user-invocable: true
disable-model-invocation: false
---

# Gateway Cutover Progress

`scripts/cutover-report.py --hours 48 --out <dir> --open` measures and draws everything below. It only reads from AWS and the metrics API.

## Site Values

| Value | Meaning |
|-------|---------|
| `$MIMIR_URL`, `$LOKI_TENANT` | Metrics base URL and `X-Scope-OrgID` |
| `~/.config/houston/gateway-cutover.json` | Which API Gateways, gateways, and backends belong to which group. `$GATEWAY_CUTOVER_CONFIG` overrides the path |

The config holds internal names, so it stays outside every repository:

```json
{
  "aws_profile": "prod",
  "aws_region": "us-east-1",
  "metric_selector": "cluster=\"prod-cluster\"",
  "gateway_label": "SCG",
  "groups": {
    "orders": {
      "gateways": ["orders-external-gateway"],
      "apis": { "prod-orders": ["orders-api", "orders-v2-api"] }
    }
  }
}
```

- A group is a Kubernetes namespace unless the request names another split
- `apis` maps each API Gateway name to the services its routes reach. The mapping comes from the live routes and the `HTTPRoute` path matches, never from name similarity
- `gateways` lists only what replaces API Gateway. An internal gateway that takes east-west calls is left out, since its traffic never went through API Gateway

## Output Requirements

- Conversion rate is new gateway requests over new gateway plus API Gateway requests in the same hour. A falling API Gateway count alone is not progress, because nights and weekends fall too
- The answer opens with the rate per group for the last full hour, then what remains per API. A group rate hides small APIs, so every API at a low rate is named even when its volume is negligible
- An hour under 100 requests is not judged by its own rate. The script switches to the total since the new gateway started, and the reply says so
- Batch traffic that has not run since the cutover is reported as undecided with the time of its next run
- The window total is compared with a week ago. A drop that began before the cutover is not blamed on it, and one that began with it is reported as possible lost traffic
- One hour at a high rate is not completion. Completion needs a full day including the peak hour, and removal of an API Gateway needs zero requests over its longest batch cycle
- Error rate and latency of the new gateway are stated as not measured unless they were queried
- The chart is a stacked time series per group, API Gateway below and the new gateway above. Output files hold production traffic numbers and are shared internally only

## Validation

- Every line under `checks` is `[x]`. A `[!]` is explained or fixed before any rate is reported
- Requests into the gateway match requests forwarded to backends within 5 percent. A larger gap means a double-counted reporter or a missing gateway
- API Gateway does not forward to the new gateway. If a route does, the same request is counted twice and the rate is wrong
- The PNG is opened and looked at before it is shared
