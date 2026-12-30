# Metrics

## Overview

This document describes the Prometheus metrics that kagent-gateway exposes, what each metric means, and how to use them for dashboards and alerts.

The gateway publishes metrics on the `/metrics` HTTP path. The default port is `8081` and can be changed with the `METRICS_PORT` environment variable. All metric names share the prefix `kagent_gateway_`.

Labels are bounded by configuration or by a fixed set of outcomes. Alert identity (alertname, fingerprint, group key) is deliberately not a label: it belongs in the logs, where it costs one line, instead of in a time series, where it costs one series per alert rule for the whole retention period.

## Metric reference

### Ingest

| Metric | Type | Description |
|--------|------|-------------|
| `kagent_gateway_webhooks_received_total{result}` | Counter | Webhook requests, by outcome. `result` is `analyzing` (alert posted, analysis started), `posted` (alert posted, analysis skipped), `empty` (no alerts in the payload), `bad_request`, `unauthorized`, or `slack_error`. |
| `kagent_gateway_alerts_received_total{severity, status}` | Counter | Individual alerts inside those webhooks. One webhook is one alert group, so this is the only view of real alert volume. An alert with no `severity` of its own inherits the group's. |
| `kagent_gateway_webhook_duration_seconds` | Histogram | Time spent serving one webhook. The analysis runs detached, so this covers decoding, filtering, and the parent post in `post` mode, which is what Alertmanager's own timeout sees. |

### Analysis pipeline

| Metric | Type | Description |
|--------|------|-------------|
| `kagent_gateway_analyses_total{agent,result}` | Counter | Agent runs, by the agent that handled the alert. `result` is `ok`, `error`, or `queue_timeout` when no analysis slot became free in time. |
| `kagent_gateway_analyses_skipped_total{reason}` | Counter | Alert groups posted but not analysed. `reason` is `resolved`, `severity`, or `deduplicated`, and with `CHAT_ACCESS_POLICIES` also `unrouted` (no policy matched), `policy_unsynced`, or `policy_invalid`. |
| `kagent_gateway_analysis_duration_seconds` | Histogram | Wall-clock duration of one agent run as the gateway sees it, around the whole A2A exchange. Buckets from 1s to 300s. |
| `kagent_gateway_analysis_queue_wait_seconds` | Histogram | Time an accepted alert group waited for a free slot before its run started. |
| `kagent_gateway_analyses_inflight` | Gauge | Agent runs currently executing. |
| `kagent_gateway_analyses_queued` | Gauge | Accepted alert groups waiting for a slot. |
| `kagent_gateway_analysis_slots` | Gauge | Configured `MAX_CONCURRENT_ANALYSES`, so saturation reads as a ratio without the query hardcoding the limit. |
| `kagent_gateway_dedupe_entries` | Gauge | Alert groups currently suppressed by the in-memory dedupe store. Expired keys linger until the next webhook sweeps them, so the value can read slightly high between requests. |

### kagent controller (A2A)

| Metric | Type | Description |
|--------|------|-------------|
| `kagent_gateway_agent_task_duration_seconds{agent,state}` | Histogram | Time the controller took to bring one agent's task to a terminal state, measured from the accepted submission to the poll that observed it. `state` is a controller state (`completed`, `failed`, `canceled`, `rejected`, `input-required`, `auth-required`) plus two the gateway adds: `timeout` when the analysis deadline hit first, and `unreachable` when polling was abandoned after repeated failures. |
| `kagent_gateway_agent_task_polls` | Histogram | `tasks/get` reads spent on one task. Together with `KAGENT_POLL_INTERVAL` this shows how much of the analysis latency is polling granularity. |
| `kagent_gateway_agent_requests_total{method, result}` | Counter | A2A JSON-RPC calls, by method (`message/send`, `tasks/get`, `tasks/cancel`) and `ok` or `error`. |
| `kagent_gateway_agent_request_duration_seconds{method}` | Histogram | Latency of one JSON-RPC call. Bounded by `KAGENT_REQUEST_TIMEOUT` and unrelated to how long the analysis itself runs. |

### Mention invocation

Present only when `SLACK_APP_TOKEN` is set. Without it the mention path never runs and these series stay at zero.

| Metric | Type | Description |
|--------|------|-------------|
| `kagent_gateway_socket_connected` | Gauge | 1 while a Socket Mode connection is established. Readiness is tied to the HTTP listener instead, because a dropped WebSocket must not restart a pod whose alert path is healthy, so this gauge is the only signal that mentions are going unanswered. |
| `kagent_gateway_socket_last_frame_timestamp_seconds` | Gauge | Unix time of the last frame read off the connection. A socket dropped upstream without a FIN leaves `socket_connected` at 1, so staleness here is what separates a live connection from a wedged one. |
| `kagent_gateway_socket_connections_total{result}` | Counter | Connection attempts. `result` is `ok`, `error`, `disconnect_requested` when Slack asked for a reconnect, which it does roughly hourly as a matter of course, or `idle_timeout` when a silent connection was given up on. |
| `kagent_gateway_chat_events_total{result}` | Counter | Mention events, by outcome. `result` is `accepted` or the drop reason: `bot`, `subtype`, `dm`, `channel_denied`, `user_denied`, `policy_unsynced`, `policy_invalid`, `not_in_thread`, `duplicate`, or `empty`. |
| `kagent_gateway_chat_turns_total{agent,result}` | Counter | Agent turns answering a mention, by the agent that handled it. `result` is `ok`, `error`, or `queue_timeout`. |
| `kagent_gateway_chat_turn_duration_seconds` | Histogram | Wall-clock duration of one turn, from the accepted event to the posted answer. |
| `kagent_gateway_chat_inflight` | Gauge | Turns currently executing. |
| `kagent_gateway_chat_slots` | Gauge | Configured `MAX_CONCURRENT_CHATS`, so saturation reads as a ratio the same way `analysis_slots` allows. |
| `kagent_gateway_chat_sessions` | Gauge | Agent sessions (A2A `contextId`) currently held for threads, one per answering Agent. Entries fall out after `CHAT_SESSION_TTL`. |
| `kagent_gateway_chat_access_denials_total{agent,reason}` | Counter | Mentions refused by the access check, by the agent the channel routes to. `reason` is `user_denied`, `policy_unsynced`, or `policy_invalid`. |
| `kagent_gateway_access_policies` | Gauge | `AgentAccessPolicy` objects in the cache. Present only with `CHAT_ACCESS_POLICIES`. |
| `kagent_gateway_access_policies_synced` | Gauge | 1 once the policy cache finished its initial list. While 0 every mention is refused as `policy_unsynced`. |
| `kagent_gateway_access_policy_reconciles_total{result}` | Counter | Policy reconciles. `result` is `ok` or `error` (status patch or watch failures, usually missing RBAC). |

### Slack

| Metric | Type | Description |
|--------|------|-------------|
| `kagent_gateway_slack_messages_total{kind, result}` | Counter | `chat.postMessage` and `chat.update` calls as logical outcomes. `kind` is `parent` for an alert the gateway published itself (`post` mode only), `thread` for the analysis reply, `orphan` for a reply posted at channel level because no thread parent was found, `status` for a mention's initial status message (`message` style only, the typing indicator is not a message), `chat` for the answer, and `hint` for an ephemeral note explaining a dropped mention. `result` is `ok`, `error`, or `attempted` for the orphan counter. |
| `kagent_gateway_slack_messages_truncated_total{kind}` | Counter | Messages cut to `SLACK_MAX_TEXT` before posting. A truncated `thread` or `chat` message means part of the reply never reached the reader. |
| `kagent_gateway_slack_api_requests_total{method, result}` | Counter | Slack Web API attempts, by method (`chat.postMessage`, `chat.update`, `chat.postEphemeral`, `assistant.threads.setStatus`, `conversations.history`, `conversations.list`, `reactions.add`, `reactions.remove`, `auth.test`) and `ok`, `rate_limited`, or `error`. Every attempt counts, so retries appear as a gap against `slack_messages_total`. The status refresh dominates the volume once mentions are in use: one turn spends one `assistant.threads.setStatus` (or `chat.update` with `CHAT_STATUS_STYLE=message`) call per `CHAT_STATUS_INTERVAL`. |
| `kagent_gateway_slack_api_request_duration_seconds{method}` | Histogram | Latency of one Slack API attempt. |
| `kagent_gateway_parent_lookups_total{result}` | Counter | Searches for the Alertmanager notification to thread under, by outcome: `found`, `not_found` after every attempt, or `error` for a failure that will not fix itself, such as a missing scope. `lookup` mode only. |
| `kagent_gateway_parent_lookup_attempts` | Histogram | History scans spent on one lookup, capped by `SLACK_LOOKUP_ATTEMPTS`. Rising counts mean the Alertmanager notification keeps landing after the webhook. |

### Build

| Metric | Type | Description |
|--------|------|-------------|
| `kagent_gateway_build_info{version, commit, rustc_version}` | Gauge | Always 1. Gateway version, git commit, and the rustc version that built it. |

No runtime or process collector is registered: the binary exposes only the series above, and container resource usage is read from the kubelet `container_*` series instead.

## Example queries

Share of alerts that reach an analysis, which shows how much of the alert volume the current filter covers:

```promql
sum(rate(kagent_gateway_analyses_total[1h]))
  /
sum(rate(kagent_gateway_webhooks_received_total{result=~"analyzing|posted"}[1h]))
```

Alert volume by severity, which is what the group-level webhook counter hides:

```promql
sum by (severity) (rate(kagent_gateway_alerts_received_total{status="firing"}[1h]))
```

Analysis outcome per agent, which is how a deployment that routes categories to specialised agents sees one of them failing while the others are healthy:

```promql
sum by (agent, result) (rate(kagent_gateway_analyses_total[1h]))
```

Why analyses are being skipped:

```promql
sum by (reason) (rate(kagent_gateway_analyses_skipped_total[1h]))
```

Analysis latency, which is the delay between the alert landing in Slack and its thread reply appearing:

```promql
histogram_quantile(0.95,
  sum by (le) (rate(kagent_gateway_analysis_duration_seconds_bucket[30m])))
```

How much of that latency the controller owns, rather than the gateway's own queueing and Slack calls:

```promql
histogram_quantile(0.95,
  sum by (le) (rate(kagent_gateway_agent_task_duration_seconds_bucket{state="completed"}[30m])))
```

Mean controller processing time per terminal state, which separates a slow successful investigation from one that spends minutes before failing:

```promql
sum by (state) (rate(kagent_gateway_agent_task_duration_seconds_sum[30m]))
  /
sum by (state) (rate(kagent_gateway_agent_task_duration_seconds_count[30m]))
```

Terminal-state mix, where anything other than `completed` means the alert got an apology instead of an analysis:

```promql
sum by (state) (rate(kagent_gateway_agent_task_duration_seconds_count[1h]))
```

Saturation of the analysis slots, as a ratio the dashboard does not have to hardcode:

```promql
max_over_time(kagent_gateway_analyses_inflight[15m])
  /
max_over_time(kagent_gateway_analysis_slots[15m])
```

Queueing delay, which is the part of the wait that the concurrency limit causes rather than the agent:

```promql
histogram_quantile(0.95,
  sum by (le) (rate(kagent_gateway_analysis_queue_wait_seconds_bucket[30m])))
```

Slack API health per method, including the throttling that a successful retry would otherwise hide:

```promql
sum by (method, result) (rate(kagent_gateway_slack_api_requests_total[15m]))
```

Thread parents that could not be found, which means analyses are landing at channel level instead of under their alert:

```promql
sum(rate(kagent_gateway_parent_lookups_total{result!="found"}[1h]))
```

Why mentions are being dropped, which is how a rule nobody remembers shows up as a bot that appears to ignore people:

```promql
sum by (result) (rate(kagent_gateway_chat_events_total[1h]))
```

`not_in_thread` and `channel_denied` both answer with an ephemeral hint, so a steady rate there is people learning the rules rather than an outage.

A steady `result="error"` here is a configuration fault rather than a timing one, usually a missing `channels:history` scope or a bot that is not a member of the channel. A rising `parent_lookup_attempts` instead means the lookup still succeeds but only after retrying, so `SLACK_LOOKUP_ATTEMPTS` and the backoff are absorbing an Alertmanager delivery delay.

## Alerting hints

In `post` mode an alert that never reaches Slack is invisible, which makes the parent-message failure rate the one signal worth paging on:

```promql
sum(rate(kagent_gateway_slack_messages_total{kind="parent",result="error"}[10m])) > 0
```

In `lookup` mode Alertmanager owns that delivery, so the equivalent signal is its own, not the gateway's.

Sustained analysis failures are worth a warning rather than a page: the alert itself still gets posted, only the automated investigation is missing.

```promql
sum(rate(kagent_gateway_analyses_total{result!="ok"}[30m]))
  /
sum(rate(kagent_gateway_analyses_total[30m])) > 0.5
```

Split that between the gateway and the controller before touching either. A warning that concentrates in one controller state names the fault directly:

```promql
sum(rate(kagent_gateway_agent_task_duration_seconds_count{state=~"timeout|unreachable"}[30m])) > 0
```

`timeout` means `KAGENT_TIMEOUT` is shorter than the investigation needs, and `unreachable` means the controller went away mid-run, which a restart or an evicted pod explains.

Truncated analyses are silent information loss, so they deserve a warning even though nothing failed:

```promql
sum(rate(kagent_gateway_slack_messages_truncated_total{kind="thread"}[1h])) > 0
```

`queue_timeout` appearing at all means alerts arrive faster than `MAX_CONCURRENT_ANALYSES` can absorb, so either the limit or the severity filter needs adjusting. `analyses_queued` staying above zero is the earlier warning for the same condition.

A Socket Mode connection that stays down means every mention goes unanswered while the alert path keeps working, which nothing else surfaces:

```promql
min_over_time(kagent_gateway_socket_connected[10m]) == 0
```

Window it over minutes rather than alerting on the instantaneous value: Slack recycles the connection roughly hourly, and the reconnect briefly reads zero.

That gauge only catches a connection the gateway knows is down. A socket dropped upstream without a FIN never wakes the read, so the gateway gives up on one that has gone silent for 90 seconds and reconnects. The frame stamp is what shows the silence itself:

```promql
time() - kagent_gateway_socket_last_frame_timestamp_seconds > 300
```

## Conclusion

Every metric carries the `kagent_gateway_` prefix and labels bounded by configuration or fixed outcomes, so cardinality stays flat however many alerts arrive. Watch `queue_timeout` and `analyses_queued` for analysis saturation, `socket_connected` and the last-frame stamp for a silent mention path, and `chat_access_denials_total` for mentions refused by an access policy.
