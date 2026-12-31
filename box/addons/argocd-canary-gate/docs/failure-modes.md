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

The chart creates a PrometheusRule from `prometheusRule.groups`, off and empty by default. The values below are a starting point for these failures. They need `serviceMonitor.enabled` and the PrometheusRule CRD in the cluster.

```yaml
prometheusRule:
  enabled: true
  additionalLabels:
    release: kube-prometheus-stack
  groups:
    - name: argocd-canary-gate
      rules:
        - alert: ArgoCDCanaryGateDown
          expr: |-
            absent(argocd_canary_gate_webhook_certificate_expiry_seconds)
          for: 5m
          labels:
            severity: critical
          annotations:
            summary: Argo CD canary gate is down
            description: '[{{ $externalLabels.cluster }}] No argocd-canary-gate replica reports metrics. Gated syncs are blocked while the webhook failurePolicy is Fail. Check the gate Pods and their scrape target.'
        - alert: ArgoCDCanaryGateCertificateExpiring
          expr: |-
            min by (cluster, namespace, job) (argocd_canary_gate_webhook_certificate_expiry_seconds) - time() < 7 * 86400
          for: 1h
          labels:
            severity: critical
          annotations:
            summary: Argo CD canary gate serving certificate is about to expire
            description: '[{{ $externalLabels.cluster }}] The serving certificate of {{ $labels.namespace }}/{{ $labels.job }} expires soon or cannot be read. Gated syncs are blocked once it expires. Renew the certificate.'
        - alert: ArgoCDCanaryGateLookupFailing
          expr: |-
            sum by (cluster, namespace, job) (increase(argocd_canary_gate_lookup_failures_total[15m])) > 0
          for: 5m
          labels:
            severity: warning
          annotations:
            summary: Argo CD canary gate cannot read Rollouts
            description: '[{{ $externalLabels.cluster }}] {{ $labels.namespace }}/{{ $labels.job }} fails to list Rollouts, so syncs follow canaryGate.onError instead of the Rollout state. Check the RBAC of the gate and the API server.'
```

| Alert | Severity | Fires when |
| --- | --- | --- |
| `ArgoCDCanaryGateDown` | critical | No replica reports metrics for 5 minutes |
| `ArgoCDCanaryGateCertificateExpiring` | critical | The serving certificate expires within 7 days or cannot be read |
| `ArgoCDCanaryGateLookupFailing` | warning | Rollout lists fail, so `canaryGate.onError` decides |

## Conclusion

The gate fails closed when it is down or cannot tell the state of the Rollouts, and fails open only on a request it cannot read. Availability of the gate is availability of syncs, so run more than one replica.
