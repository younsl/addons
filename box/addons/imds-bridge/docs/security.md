# Security

How imds-bridge limits where credentials and tokens can go, for anyone reviewing the [sidecar](https://kubernetes.io/docs/concepts/workloads/pods/sidecar-containers/) before running it.

## Guarantees

- The metadata listener refuses to bind anything but loopback, so credentials never leave the pod network namespace. Every container in the pod can read them, which is already true for Pod Identity itself.
- The token file is only sent to loopback or the well-known container credentials addresses, the same allowlist the AWS SDKs apply.
- Credentials and tokens are never logged.

## Conclusion

Credentials stay inside the pod network namespace, the token file goes only to the addresses the AWS SDKs allow, and neither is ever logged. The sidecar gives the containers of a pod no access they did not already have through Pod Identity.
