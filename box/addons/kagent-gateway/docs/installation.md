# Installation

This guide covers installing the gateway with its [Helm](https://helm.sh/) chart, which is distributed as an OCI artifact. It is for operators adding the gateway to a cluster that already runs [kagent](https://kagent.dev).

## Prerequisites

- A kagent controller and at least one Agent in the cluster. The defaults expect the controller at `http://kagent-controller.kagent:8083` and an Agent named `alert-triage-agent`.
- A Slack app whose bot is a member of the alert channels. See [Slack app](slack-app.md).
- An Alertmanager receiver that calls the gateway. See [Alertmanager](alertmanager.md).

## Slack Secret

Create a Secret with the bot token and the app-level token. Leave out the `SLACK_APP_TOKEN` line when mentions stay off:

```bash
kubectl create secret generic kagent-gateway-slack \
  --namespace kagent \
  --from-literal=SLACK_BOT_TOKEN=${SLACK_BOT_TOKEN} \
  --from-literal=SLACK_APP_TOKEN=${SLACK_APP_TOKEN}
```

## Install

List the published chart versions with [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md):

```bash
crane ls ghcr.io/younsl/charts/kagent-gateway
```

Then install the chart:

```bash
helm install kagent-gateway \
  oci://ghcr.io/younsl/charts/kagent-gateway \
  --namespace kagent \
  --set slack.parentMode=lookup \
  --set slack.defaultChannel=alerts-test \
  --set slack.existingSecret=kagent-gateway-slack \
  --set kagent.agent=alert-triage-agent \
  --set serviceMonitor.enabled=true
```

`serviceMonitor.enabled` needs the Prometheus Operator CRDs, so drop that line on a cluster without them.

Keep `replicaCount` at 1. Deduplication and thread sessions live in memory per replica, so a second one can analyse the same alert group twice.

## Optional features

| Value | Effect |
| --- | --- |
| `chat.enabled` | Answers bot mentions inside threads. See [Mention invocation](mention-invocation.md). |
| `chat.accessPolicies.enabled` | Routes every mention and alert through `AgentAccessPolicy` objects. See [Agent access policy](access-policy.md). |
| `webhook.existingSecret` | Requires a bearer token on the webhook, read from the `WEBHOOK_BEARER_TOKEN` key. |

## Values reference

See the [chart README](../charts/kagent-gateway/README.md) for the full values table.

## Conclusion

An install needs the Slack Secret, a default channel, and the name of an existing Agent. Start with alert analysis alone, then turn on mentions and access policies once replies land in the right thread.
