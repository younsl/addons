# Installing the storage controllers

AWS access and chart values of the storage controllers. For the operator, see [Installation](../installation.md).

## Prerequisites

Only `instance-volume-autoscaler` needs AWS access. With EKS Pod Identity it needs:

1. The EKS Pod Identity Agent add-on on the cluster.
2. An IAM role with the [IAM](#iam) policy and a trust policy for `pods.eks.amazonaws.com`.
3. An EKS Pod Identity association from the role to the ServiceAccount `system-configuration-operator-storage` in `kube-system`.
4. The SSM Agent and the `AmazonSSMManagedInstanceCore` policy on every target instance.

With IRSA instead, set `eks.amazonaws.com/role-arn` in `storageController.serviceAccount.annotations`.

## IAM

Replace `123456789012` with your account ID.

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "DiscoverInstancesAndVolumes",
      "Effect": "Allow",
      "Action": ["ec2:DescribeInstances", "ec2:DescribeVolumes", "ec2:DescribeVolumesModifications"],
      "Resource": "*"
    },
    {
      "Sid": "ModifyRootVolume",
      "Effect": "Allow",
      "Action": "ec2:ModifyVolume",
      "Resource": "arn:aws:ec2:*:123456789012:volume/*"
    },
    {
      "Sid": "RunResizeCommandsViaSSM",
      "Effect": "Allow",
      "Action": "ssm:SendCommand",
      "Resource": ["arn:aws:ssm:*::document/AWS-RunShellScript", "arn:aws:ec2:*:123456789012:instance/*"]
    },
    {
      "Sid": "ReadSSMCommandResults",
      "Effect": "Allow",
      "Action": ["ssm:GetCommandInvocation", "ssm:DescribeInstanceInformation"],
      "Resource": "*"
    },
    {
      "Sid": "ReadInstanceTypeEBSCapabilitiesForThroughputRecommendations",
      "Effect": "Allow",
      "Action": "ec2:DescribeInstanceTypes",
      "Resource": "*"
    }
  ]
}
```

`ec2:DescribeInstanceTypes` is only for [throughput recommendations](throughput-recommendation.md). The [protective auto-cordon](protective-auto-cordon.md) needs no IAM permission. Both features need `get`, `list`, and `patch` on `nodes`, and the cordon also `patch` on `nodes/status`. The chart grants them.

This role bounds what can be resized, whatever the autoscalers say. To limit it, add a tag condition to the two mutating statements: `"Condition": {"StringEquals": {"aws:ResourceTag/volume-autoscaler": "enabled"}}` on `ModifyRootVolume` (volume tags), and `ssm:resourceTag/volume-autoscaler` on the instance in `RunResizeCommandsViaSSM`. See [Who can create an autoscaler](instance-volume-autoscaler.md#who-can-create-an-autoscaler).

## Install

Every controller runs by default. To leave one out, list the others in the `controllers` value. The chart grants permissions only for the ones listed.

| Controller | AWS IAM policy | `storage.metrics.url` |
| --- | --- | --- |
| `instance-volume-autoscaler` | needed | for throughput recommendations |
| `persistent-volume-claim-autoscaler` | none | needed, else `FailedGetResourceMetric` |
| `unused-volume-scan` | none | none |

```yaml
storage:
  metrics:
    url: http://prometheus.monitoring:9090
```

```bash
helm upgrade --install system-configuration-operator \
    oci://ghcr.io/younsl/charts/system-configuration-operator \
    --version x.y.z \
    --namespace kube-system \
    -f values.yaml
```

The region comes from `storage.region`, else `AWS_REGION`, else the instance metadata. Pod settings are under `storageController`. CRDs are installed with `crds.install` and kept on uninstall by `crds.keep`.

Nothing is resized until an autoscaler targets it, so apply one next:

```bash
kubectl apply -f examples/storage/instance.yaml
kubectl get iva
```

## Conclusion

Set up the IAM role and its association, install the chart with `storage.metrics.url`, then apply an autoscaler for every group of instances or claims to grow.
