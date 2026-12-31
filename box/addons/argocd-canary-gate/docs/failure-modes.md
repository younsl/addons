# Failure modes

What happens to a sync when the gate, or something it depends on, fails.

| Failure | Result | Controlled by |
| --- | --- | --- |
| The gate is unreachable | Gated syncs are blocked | `webhook.failurePolicy`, `Fail` by default |
| The Rollout list fails, or Argo CD reports the health of an Application on another cluster as `Unknown` | The sync is denied | `canaryGate.onError`, `deny` by default |
| The AdmissionReview is malformed | The sync is allowed with a warning | Not configurable |
| The Event write fails | The verdict stands and the failure is logged | Not configurable |

The first two fail closed, so an outage blocks syncs rather than silently waving them through. Run more than one replica for that reason.

A malformed AdmissionReview fails open, because the gate cannot judge what it cannot read.

## Alerts

The chart ships alert rules for these failures as a PrometheusRule, off by default. It needs `serviceMonitor.enabled` and the PrometheusRule CRD in the cluster.

```yaml
prometheusRule:
  enabled: true
  additionalLabels:
    release: kube-prometheus-stack
```

| Alert | Severity | Fires when |
| --- | --- | --- |
| `ArgoCDCanaryGateDown` | critical | No replica reports metrics for 5 minutes |
| `ArgoCDCanaryGateCertificateExpiring` | critical | The serving certificate expires within 7 days or cannot be read |
| `ArgoCDCanaryGateLookupFailing` | warning | Rollout lists fail, so `canaryGate.onError` decides |

- `prometheusRule.groups` holds the rules. Setting it replaces all of them, so copy the defaults you keep.

## Conclusion

The gate fails closed when it is down or cannot tell the state of the Rollouts, and fails open only on a request it cannot read. Availability of the gate is availability of syncs, so run more than one replica.
