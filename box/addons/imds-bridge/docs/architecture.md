# Architecture

How imds-bridge gets the credentials of the pod role to an application that only reads the instance metadata service, for anyone deciding whether the [sidecar](https://kubernetes.io/docs/concepts/workloads/pods/sidecar-containers/) fits their workload.

![imds-bridge architecture](assets/architecture.svg)

The registry container and the sidecar share the pod network namespace, so the instance metadata endpoint exists only on the loopback of that pod. The sidecar is the only container that talks to the Pod Identity Agent on the node, and the registry keeps its direct path to S3.

## Why

Some applications build their own credential chain instead of using the AWS SDK default one. The S3 storage driver of [distribution](https://github.com/distribution/distribution) 2.8, which the [Harbor](https://github.com/goharbor/harbor) registry is built from, is one example. Such a chain ignores both IAM Roles for Service Accounts and EKS Pod Identity, so the only refreshing provider left is the instance role, which grants the node role to the pod.

imds-bridge keeps that provider and replaces what it talks to. The application is pointed at loopback, where the sidecar answers in the instance metadata format with the credentials of the pod role.

## How it works

1. The Pod Identity webhook injects the container credentials URI and the token file into every container of the pod, the sidecar included.
2. A background task in the sidecar reads the token file and fetches credentials from the Pod Identity Agent on the node, every 60 seconds by default.
3. The application asks the sidecar for an IMDSv2 session token, the role name, and the role credentials, exactly as it would ask the real instance metadata service.
4. The application calls AWS directly. Only credentials pass through the sidecar, never data.

The application refreshes by itself, because the instance role provider fetches again when the reported expiration is reached. The sidecar reports an expiration five minutes earlier than the real one, so a client without an expiry window still rotates before the credentials die.

## Scope

EKS Pod Identity is the only credential source. IAM Roles for Service Accounts would need an STS client and TLS in the binary, which this project leaves out to stay small.

## Conclusion

imds-bridge keeps the instance role provider of the application and swaps what that provider talks to, so the pod role replaces the node role without a change to the application. Only credentials pass through the sidecar, and EKS Pod Identity is the only source it reads them from.
