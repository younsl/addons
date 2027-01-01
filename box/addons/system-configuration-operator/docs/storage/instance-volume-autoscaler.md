# InstanceVolumeAutoscaler

## Overview

An InstanceVolumeAutoscaler (short name `iva`) is a cluster-scoped custom resource modeled on the HorizontalPodAutoscaler. It declares which EC2 instances get their root EBS volume grown on root filesystem utilization, and how far. No other instance is ever resized.

<p align="center"><a href="../assets/volume-path.svg"><img src="../assets/volume-path.png" alt="A root volume grows first, and its filesystem follows over SSM" width="760"></a></p>

```yaml
apiVersion: storage.system-configuration-operator.sh/v1alpha1
kind: InstanceVolumeAutoscaler
metadata:
  name: database
spec:
  scaleTargetRef:
    kind: TagSelector
    tags:
      Role: database
  maxCapacity: 2Ti
  metrics:
    - type: Resource
      resource:
        name: storage
        target:
          type: Utilization
          averageUtilization: 70
  behavior:
    scaleUp:
      selectPolicy: Max
      policies:
        - type: Percent
          value: 20
        - type: GiB
          value: 50
```

Examples by [instance ID](../../examples/storage/instance.yaml) and [tags](../../examples/storage/tag-selector.yaml). The chart value is `instanceVolumeAutoscalers`.

## Volumes only grow

> [!WARNING]
> Unlike an HPA, an InstanceVolumeAutoscaler has no scale down. Every resize is permanent, so plan `maxCapacity` before you apply one.

- EBS cannot shrink a volume, and the added capacity is billed until it is deleted.
- Lowering `maxCapacity` or deleting the autoscaler only stops further growth. Getting capacity back takes a smaller volume, a data copy, and a root device swap, with downtime.
- Set `maxCapacity` to the largest size you are willing to pay for. After repeated `SuccessfulRescale` Events, find what fills the disk.

## Who can create an autoscaler

Whoever can create or edit one can have the controller grow volumes and their bill, run its fixed resize script as root over SSM, and cordon the Node, on any instance its IAM role reaches.

- Grant `create`, `update`, and `patch` on `instancevolumeautoscalers` only to cluster administrators or the GitOps controller.
- Bound the role with a tag condition on `ec2:ModifyVolume` and `ssm:SendCommand`, see [IAM](installation.md#iam).

## Mapping to the HPA

Conditions, Events, and `selectPolicy` are the same as on an HPA. `maxReplicas` becomes `maxCapacity`, a `Pods` policy becomes `GiB`, `cooldownDuration` replaces `periodSeconds` and `stabilizationWindowSeconds`, and `behavior.scaleDown` does not exist.

## Spec

| Field | Default | Meaning |
| --- | --- | --- |
| `scaleTargetRef.kind: Instance` | | One instance by ID in `name` (`i-0123456789abcdef0`) |
| `scaleTargetRef.kind: TagSelector` | | Every instance with all listed `tags`, exact values |
| `maxCapacity` | required | The ceiling, such as `500Gi`, `2Ti`, `500G`, or `1e12`, rounded up to whole GiB. A step past it is not taken |
| `metrics` | 80 percent | At most one `storage` utilization target |
| `behavior.scaleUp.policies` | 10 percent and 1 GiB | `Percent` of the current capacity, rounded up to whole GiB, or a fixed `GiB` amount. Every step is at least 1 GiB |
| `behavior.scaleUp.selectPolicy` | `Max` | Largest step (`Max`) or smallest (`Min`). `Disabled` stops measuring and resizing |
| `behavior.scaleUp.cooldownDuration` | `6h` | Time between two modifications of one volume (`6h30m`, `390m`), at least `6h` |
| `alertEnabled` | `true` | `false` mutes this autoscaler's alerts. `alertmanager.enabled` is the master gate |

The `6h` floor keeps a volume within [the four modifications EBS accepts in a rolling 24 hours][ebs-modify-limit]. The EC2 API returns only the latest one, so the controller cannot count them.

## Validation

The CRD schema and CEL rules reject an invalid spec at `kubectl apply`:

- mixed `name` and `tags`, a `TagSelector` without tags, or an instance ID that is not `i-` and 8 to 17 hex digits
- an empty tag key or value, a key over 128 or a value over 256 characters, more than 50 tags
- a `maxCapacity` that is not a quantity (`10GB`) or is under `1Gi`
- a `cooldownDuration` outside `h`, `m`, and `s` units (`1d`, `1.5h`) or shorter than `6h`
- an unsupported type, a utilization outside 1 to 100, a step under 1, more than one metric

The controller repeats the checks and marks a spec stored before a CRD upgrade with `InvalidSpec`.

## Overlapping autoscalers

When two autoscalers target the same instance, both stop scaling all of their instances and report `AmbiguousSelector` with a Warning Event naming the other. Use disjoint tags, or drop the matching tag and target the instance by ID.

## Status

```console
$ kubectl get iva
NAME       TARGET                  STATUS              VOLUMES  UTILIZATION  MAXSIZE  LASTSCALE  AGE
database   Env=prod,Role=database  Cooldown            3        92%/70%      2Ti      2h         30d
```

- `STATUS` is the condition reason to look at first, `Ready` when all three are healthy.
- `VOLUMES` counts the targeted root volumes, and `UTILIZATION` is the fullest disk against the target, `<unknown>` until measured.

The leader rewrites the status after every pass. `instances[]` holds `currentCapacity`, `desiredCapacity`, `currentUtilization`, `lastScaleTime`, `cooldownUntil`, and a `reason`.

| Reason | Meaning |
| --- | --- |
| `BelowTarget`, `SucceededRescale` | Nothing to do, or grown this pass |
| `Cooldown` | May grow again at `cooldownUntil` |
| `MaxCapacityReached` | The next step would exceed `maxCapacity` |
| `DryRun` | `desiredCapacity` shows what would happen |
| `ScalingDisabled`, `AmbiguousSelector` | `selectPolicy` is `Disabled`, or another autoscaler targets the instance |
| `FailedGetResourceMetric` | SSM could not measure usage |
| `FailedRescale` | Modification or filesystem resize failed |
| `NoRootVolume` | No resolvable root EBS volume |

| Condition | Healthy | Otherwise |
| --- | --- | --- |
| `ScalingActive` | `True`: `ValidMetricFound` | `False`, first match: `InvalidSpec`, `ScalingDisabled`, `FailedGetScale` (instance discovery failed), `AmbiguousSelector`, `NoMatchingInstances`, `FailedGetResourceMetric` |
| `AbleToScale` | `True`: `ReadyForNewScale`, `SucceededRescale` | `False`: `FailedRescale`, `Cooldown` |
| `ScalingLimited` | `False`: `DesiredWithinRange` | `True`: `MaxCapacityReached` |

```bash
kubectl describe iva database
kubectl get events --field-selector involvedObject.kind=InstanceVolumeAutoscaler -n default
```

## Migrating from config policies

The `defaultPolicy` and `policies` config keys are retired and only log a warning. `alertEnabled` keeps its name.

| Config key | Autoscaler |
| --- | --- |
| `instanceSelector.tags` | `scaleTargetRef.kind: TagSelector` with `tags`. A Name regex has no equivalent |
| `usageThresholdPercent` | `metrics[0].resource.target.averageUtilization` |
| `growMode: percent`, `growPercent` | A `Percent` policy |
| `growMode: absolute`, `growAmount` | A `GiB` policy |
| `maxVolumeSizeGiB` | `maxCapacity` with a `Gi` suffix |
| `paused: true` | `behavior.scaleUp.selectPolicy: Disabled` |
| `weight` | None |
| `defaultPolicy` | None. Tag the group and use a `TagSelector` |

[ebs-modify-limit]: https://docs.aws.amazon.com/ebs/latest/userguide/ebs-modify-volume.html

## Conclusion

An InstanceVolumeAutoscaler grows root volumes once usage reaches the target, up to `maxCapacity`, and never shrinks them. `kubectl get iva` shows why something did not grow.
