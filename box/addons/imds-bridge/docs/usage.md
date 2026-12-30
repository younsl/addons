# Usage

How to add imds-bridge to a pod, for anyone running an application that reads its AWS credentials from the instance metadata service.

## Sidecar

Run imds-bridge as a [native sidecar](https://kubernetes.io/docs/concepts/workloads/pods/sidecar-containers/) (an init container with restart policy Always) so it is ready before the application starts, and set one environment variable on the application container. See [example-pod.yaml](../example-pod.yaml) for a full Pod.

```yaml
env:
  - name: AWS_EC2_METADATA_SERVICE_ENDPOINT
    value: http://127.0.0.1:1338
```

## Requirements

- An EKS Pod Identity association for the service account of the pod.
- An application SDK that reads the instance metadata endpoint variable. Verified with the aws-sdk-go 1.55.8 instance role provider, the one the Harbor 2.16.0 registry uses.
- No static keys left in the application config or environment. They sit earlier in the chain and win.

## Failure behavior

When the sidecar is down, the application fails to get credentials. It does not fall back to the node role, because the endpoint override also hides the real instance metadata service.

## Conclusion

A pod needs three things: imds-bridge as a native sidecar, the instance metadata endpoint variable on the application container, and a Pod Identity association for its service account. Remove every static key first, because a key left in the config wins over the sidecar.
