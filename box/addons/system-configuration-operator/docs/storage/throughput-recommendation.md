# Node throughput recommendations

Recommends a gp3 throughput, and the IOPS it requires, for every Kubernetes Node in the cluster. It is disabled by default and writes the result as Node annotations:

```console
$ kubectl get node ip-10-0-1-5.ap-northeast-2.compute.internal \
    -o jsonpath='{.metadata.annotations.volume-autoscaler\.sh/throughput-recommendation}'
increase
```

The recommender itself never modifies a volume. An operator reviews the annotation and applies it with `aws ec2 modify-volume`. The demand comes from node exporter counters in Prometheus or Mimir.

## Applying recommendations on resize

Once enabled, the resize loop also adds a fresh increase to a size expansion it is already making, on EKS nodes an InstanceVolumeAutoscaler targets.

<p align="center"><a href="../assets/storage/throughput-flow.svg"><img src="../assets/storage/throughput-flow.png" alt="The controller applies a recommendation only along with a resize" width="760"></a></p>

- A decrease or a throughput-only change is never issued.
- A recommendation older than two recommender intervals is ignored.
- The outcome counts in `volume_autoscaler_throughput_apply_total{result}`.

Set `throughputRecommendation.applyOnResize: false` to keep the recommendations advisory only. See [designs/throughput-apply-on-resize.md](designs/throughput-apply-on-resize.md) for the apply rules, and [designs/ebs-throughput-recommendation.md](designs/ebs-throughput-recommendation.md) for the annotations, decision rules, RBAC, and IAM.

## Conclusion

Enabling the recommender also applies increases along with a resize, unless `applyOnResize` is off.
