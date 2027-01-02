# Configuration

All settings are CLI flags backed by environment variables. The Helm chart sets them from [values.yaml](../charts/aws-health-event-notifier/values.yaml).

| Env | Default | Description |
|-----|---------|-------------|
| SLACK_WEBHOOK_URL | _(required)_ | Slack Incoming Webhook URL |
| OPERATION_MODE | account | `account` or `organization`, see [Organization mode](#organization-mode) |
| POLL_INTERVAL_SECS | 60 | Poll interval |
| INITIAL_LOOKBACK_SECS | 3600 | Lookback window when the ledger has no cursor yet |
| COLD_START_SUPPRESS | true | Record the backlog without sending when the ledger has no cursor yet |
| ALLOW_CATEGORIES / DENY_CATEGORIES | _(empty)_ | Filter by event type category |
| ALLOW_SERVICES / DENY_SERVICES | _(empty)_ | Filter by AWS service code |
| ALLOW_REGIONS / DENY_REGIONS | _(empty)_ | Filter by AWS region code (`global` always allowed unless denied) |
| ALLOW_EVENT_CODES / DENY_EVENT_CODES | _(empty)_ | Filter by `SERVICE/EVENT_TYPE_CODE` pair (e.g. VPN/AWS_VPN_REDUNDANCY_LOSS) |
| ALLOW_ACCOUNTS / DENY_ACCOUNTS | _(empty)_ | Filter by 12-digit account ID, organization mode only |
| REMINDER_OFFSETS_HOURS | 24 | Reminder offsets before start time |
| LEADER_ELECTION | false | Elect one active replica through a Lease, record deliveries in a ConfigMap |
| LEASE_NAME / LEDGER_CONFIGMAP | aws-health-event-notifier-leader / -ledger | Lease and ledger ConfigMap names |
| LEASE_DURATION_SECS / RENEW_DEADLINE_SECS / RETRY_PERIOD_SECS | 15 / 10 / 2 | Election timing |
| ADMIN_ADDR | 0.0.0.0:8081 | Admin server (/healthz, /readyz, /metrics) |

## Organization mode

> Available since app version 0.5.0.

One release reads the AWS Health events of every account in the AWS organization. An event that affects several accounts posts once and names them.

Finish these steps before enabling it:

- [Enable the organizational view](https://docs.aws.amazon.com/health/latest/ug/enable-organizational-view.html) in the management account.
- [Register the delegated administrator](https://docs.aws.amazon.com/health/latest/ug/register-a-delegated-administrator.html), the account the pod runs in.
- Attach the [organization mode policy](iam.md#organization-mode) to the role of the pod.

```yaml
replicaCount: 2

leaderElection:
  enabled: true

operationMode: organization

filter:
  denyAccounts:
    - "123456789012"
```

- Quote account IDs. An unquoted ID is a YAML number, and the chart schema rejects it.
- The account lists select accounts within an event. An event for a denied and an allowed account posts for the allowed one only.
- Public events belong to no account and always pass the account lists. Narrow them with the region and service lists.
- The daemon does not start if an account list is set in account mode, or if the organizational view cannot be read.
- Changing the mode of an existing release clears its ledger, so the next cycle is a cold start and old events do not flood the channel.
- Each poll reaches back 1 hour instead of 5 minutes, since AWS does not document how late an event appears in the organizational view. An `INITIAL_LOOKBACK_SECS` below 1 hour is raised to 1 hour.

## Manual send

The `send` subcommand lists recent events in the terminal, previews the Slack message of each one you pick, and posts it after confirmation. It ignores the delivery ledger and the allow and deny filters. Set `SLACK_WEBHOOK_URL` and AWS credentials first.

```bash
aws-health-event-notifier send
```

Run it with `--help` for the lookback window, service and category filters, and sending by event ARN.
