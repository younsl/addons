# Storage controllers

The storage controllers grow two kinds of volumes when usage crosses a threshold: the root filesystem (ext2/3/4 or XFS) of **EC2 instances**, standalone or EKS nodes, and **PersistentVolumeClaims**. Only what an autoscaler resource targets is resized. They run in a Deployment of their own, and `--controllers` picks which ones, see [CLI](cli.md#the---controllers-flag).

On an instance they use SSM Run Command instead of SSH, see [How it works](how-it-works.md#ssm-execution-context). They replace the volume-autoscaler addon, see [Migration](../migration.md).

![Storage controllers architecture](../assets/storage/architecture-simple.svg)

## Features

| Feature | Active |
| --- | --- |
| [InstanceVolumeAutoscaler](instance-volume-autoscaler.md): grows root volumes of instances selected by ID or tags | When you create one |
| [PersistentVolumeClaimAutoscaler](persistent-volume-claim-autoscaler.md): grows one claim or every claim of a StatefulSet, from `kubelet_volume_stats_*` in Prometheus or Mimir | When you create one |
| Safety guards: max capacity, a 6-hour minimum cooldown that stays within the EBS limit of four modifications per 24 hours, and dry run | Always, dry run is opt-in |
| [High availability](how-it-works.md#high-availability) through leader election | Across replicas |
| [Protective auto-cordon](protective-auto-cordon.md): keeps new Pods off an EKS node whose root disk crossed the threshold, and uncordons it once usage is back under | Always |
| [Unused volume identification](unused-volumes.md) | On by default |
| [Throughput recommendations](throughput-recommendation.md) for gp3, applied along with a resize | Opt-in |
| [Orphan PVC cleanup](orphan-pvc-cleanup.md): deletes unused claims after a notice, never a volume | Opt-in |

## Documentation

- Set up: [Installation](installation.md), [Configuration](configuration.md), [CLI](cli.md)
- Understand: [How it works](how-it-works.md)
- Observe: [Metrics](metrics.md), [Alerting](alerting.md), [Grafana annotations](grafana-annotations.md)
- Designs: [throughput recommendation](designs/ebs-throughput-recommendation.md), [throughput on resize](designs/throughput-apply-on-resize.md), [protective auto-cordon](designs/protective-auto-cordon.md), [unused volumes](designs/unused-volume-identification.md), [orphan PVC cleanup](designs/orphan-pvc-cleanup.md)

## Conclusion

The controllers grow the volume and the filesystem in place, act only on what an autoscaler targets, and guard every resize with a size cap, a cooldown, and dry run.
