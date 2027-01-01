# Logs

> Available since app version 0.2.0.

Every container logs JSON lines to stdout. Set the level and the format with the chart values `logging.level` and `logging.format`. This page lists the lines to search for when something stopped working.

## A component stopped

| Level | Message | Meaning |
| --- | --- | --- |
| INFO | `Shutdown signal received, stopping` | A normal stop. `signal` and `uptime_seconds` say when and how |
| INFO | `<name> stopped` | The end of a normal stop |
| WARN | `Still stopping, ...` | The stop takes more than 20 seconds |
| ERROR | `<name> stopped without a shutdown signal` | It ended by itself, usually after a lost lease |
| ERROR | `<name> failed, ...` | A startup or server error, with the cause |
| ERROR | `<name> panicked, ...` | A bug, with `location` and `thread` |
| ERROR | `Lost the leader lease, ...` | The leader could not renew its Lease and hands over |
| ERROR | `HTTP server failed, ...` | The port is taken, so the probes fail |

A `Starting <name>` line with none of these before it means that the container was killed, for example out of memory. `kubectl describe pod` shows the reason.

## A loop stalled

A watchdog thread in each component checks every loop that acts. It logs `Loop is stalled, ...` at ERROR, repeats it every 5 minutes, and logs `Loop is running again` at INFO when the loop recovers.

| `phase` | Meaning |
| --- | --- |
| `running` | A pass started and has not finished, often a hanging API call |
| `idle` | No pass started although there is work |

| `loop` | Component |
| --- | --- |
| `node_configuration`, `agent_daemon_set`, `cleanup` | Node controller |
| `node_agent` | Agent |
| `resizer`, `throughput_recommender`, `unused_volume_scan`, `persistent_volume_claim_autoscaler` | Storage controller |

`elapsed_seconds` is how long it has lasted and `limit_seconds` is the limit it passed. The limits follow the configured intervals and timeouts. A standby runs no loop, so it logs none of this.

## A volume did not grow

| Level | Message | Meaning |
| --- | --- | --- |
| ERROR | `root volume growth failed, ...` | One growth of a root volume failed at `stage` |
| ERROR | `PersistentVolumeClaim growth failed, ...` | The API server rejected the new size |
| ERROR | `PersistentVolumeClaim growth has not finished, ...` | Accepted more than 15 minutes ago and still pending, repeated every 15 minutes |
| ERROR | `PersistentVolumeClaimAutoscaler cannot grow its claims` | No usable target or metric, logged when `reason` changes |
| WARN | `target exceeds max volume size, skipping` | The root volume reached `maxCapacity` |

The `stage` of a root volume tells what is left behind:

| `stage` | Volume | Filesystem | Next try |
| --- | --- | --- | --- |
| `modify` | Unchanged | Unchanged | Next pass |
| `wait` | Accepted, may still grow | Unchanged | After the cooldown |
| `resize` | Grown | Unchanged | After the cooldown |

After `wait` or `resize` the disk stays full until the cooldown ends. Extend the partition and the filesystem by hand to free it sooner.

## Queries

These are [LogQL](https://grafana.com/docs/loki/latest/query/) queries. Change the stream selector to your labels.

```logql
{namespace="kube-system", pod=~"system-configuration-operator.*"} | json | level="ERROR"
{namespace="kube-system", pod=~"system-configuration-operator.*"} |= "Loop is stalled" | json
{namespace="kube-system", pod=~"system-configuration-operator-storage.*"} |= "growth" | json | level="ERROR"
```

## Conclusion

Search for ERROR first. The message names the failure, and the fields name the loop, volume, or claim. A component that was killed leaves no last line.
