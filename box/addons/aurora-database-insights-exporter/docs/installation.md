# Installation

[Helm](https://github.com/helm/helm) chart is the recommended way to install aurora-database-insights-exporter on Kubernetes. This document covers prerequisites (Helm and IAM), install, OCI registry usage, and values reference.

## Prerequisites

### Helm

[OCI registry](https://helm.sh/docs/topics/registries/) support was introduced as experimental in Helm v3.8.0 and became GA in [v3.13.0](https://github.com/helm/helm/releases/tag/v3.13.0). Helm v3.8.0+ is required to use OCI-based chart installation.

### IAM

The exporter role needs RDS discovery and Performance Insights read access, plus KMS access when Performance Insights uses a customer managed key. Grant it to the pod through EKS Pod Identity or IRSA (the `eks.amazonaws.com/role-arn` ServiceAccount annotation in the install command below).

#### Which case applies

Performance Insights encrypts its data with either the AWS managed key `aws/rds` or a customer managed key (CMK). Each instance picks its key when Performance Insights is turned on, so one account can hold both. If any target instance uses a CMK, use case 2.

| Case | Statements |
| --- | --- |
| [Case 1](#case-1-aws-managed-key-awsrds): every target instance uses `aws/rds` | `DiscoverAuroraInstances`, `ReadPerformanceInsights` |
| [Case 2](#case-2-customer-managed-key): any target instance uses a CMK | Case 1 plus `DecryptPerformanceInsightsData` |

Find the key of each instance, then whether it is AWS managed (`AWS`) or customer managed (`CUSTOMER`):

```bash
aws rds describe-db-instances \
  --query 'DBInstances[?PerformanceInsightsEnabled].[DBInstanceIdentifier,PerformanceInsightsKMSKeyId]' \
  --output table

aws kms describe-key --key-id <PerformanceInsightsKMSKeyId> --query 'KeyMetadata.KeyManager'
```

#### Case 1: AWS managed key (aws/rds)

No KMS statement is needed. The `aws/rds` key policy already allows principals in the account to use the key through RDS.

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "DiscoverAuroraInstances",
      "Effect": "Allow",
      "Action": "rds:DescribeDBInstances",
      "Resource": "arn:aws:rds:ap-northeast-2:123456789012:db:*"
    },
    {
      "Sid": "ReadPerformanceInsights",
      "Effect": "Allow",
      "Action": [
        "pi:GetResourceMetrics",
        "pi:DescribeDimensionKeys",
        "pi:GetDimensionKeyDetails"
      ],
      "Resource": "arn:aws:pi:ap-northeast-2:123456789012:metrics/rds/*"
    }
  ]
}
```

#### Case 2: customer managed key

`DecryptPerformanceInsightsData` adds `kms:Decrypt` and `kms:GenerateDataKey` on every CMK that encrypts Performance Insights on a target instance. List each key ARN in `Resource`. Following the [AWS example for a customer managed key](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/USER_PerfInsights.access-control.cmk-policy.html), the conditions pin `kms:ViaService` to `rds.ap-northeast-2.amazonaws.com` and the encryption context to `service=pi` and `aws:pi:service=rds`, so the role cannot decrypt with the key for anything other than reading Performance Insights. The key policy has to delegate to IAM, which the default `Enable IAM User Permissions` statement does.

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "DiscoverAuroraInstances",
      "Effect": "Allow",
      "Action": "rds:DescribeDBInstances",
      "Resource": "arn:aws:rds:ap-northeast-2:123456789012:db:*"
    },
    {
      "Sid": "ReadPerformanceInsights",
      "Effect": "Allow",
      "Action": [
        "pi:GetResourceMetrics",
        "pi:DescribeDimensionKeys",
        "pi:GetDimensionKeyDetails"
      ],
      "Resource": "arn:aws:pi:ap-northeast-2:123456789012:metrics/rds/*"
    },
    {
      "Sid": "DecryptPerformanceInsightsData",
      "Effect": "Allow",
      "Action": [
        "kms:Decrypt",
        "kms:GenerateDataKey"
      ],
      "Resource": [
        "arn:aws:kms:ap-northeast-2:123456789012:key/11111111-2222-3333-4444-555555555555"
      ],
      "Condition": {
        "StringEquals": {
          "kms:ViaService": "rds.ap-northeast-2.amazonaws.com"
        },
        "ForAnyValue:StringEquals": {
          "kms:EncryptionContext:service": "pi",
          "kms:EncryptionContext:aws:pi:service": "rds"
        }
      }
    }
  ]
}
```

#### Missing KMS access

Performance Insights checks the key only for sensitive data: `DescribeDimensionKeys`, `GetDimensionKeyDetails`, and `GetResourceMetrics` grouped or filtered by a sensitive dimension such as `db.user` or `db`. Since 0.2.0 the `db.user` and `db` breakdowns ride in the same `GetResourceMetrics` call as `db_load`, so without `DecryptPerformanceInsightsData` the whole call fails for every instance on a CMK. It shows as `aurora_dbinsights_up == 0` and a growing `aurora_dbinsights_pi_api_errors_total{error_kind="auth"}`.

## Install

```bash
helm install aurora-database-insights-exporter charts/aurora-database-insights-exporter \
  --namespace monitoring \
  --create-namespace \
  --set config.aws.region=ap-northeast-2 \
  --set serviceAccount.annotations."eks\.amazonaws\.com/role-arn"=arn:aws:iam::123456789012:role/adie
```

## Install from OCI registry

List available chart versions with [crane](https://github.com/google/go-containerregistry/tree/main/cmd/crane):

```bash
crane ls ghcr.io/younsl/charts/aurora-database-insights-exporter
```

Install directly from OCI registry:

```bash
helm install aurora-database-insights-exporter oci://ghcr.io/younsl/charts/aurora-database-insights-exporter \
  --namespace monitoring \
  --create-namespace \
  --version 0.3.1 \
  --set config.aws.region=ap-northeast-2
```

Or pull the chart locally first, then install:

```bash
helm pull oci://ghcr.io/younsl/charts/aurora-database-insights-exporter \
  --untar --version 0.3.1

helm install aurora-database-insights-exporter ./aurora-database-insights-exporter \
  --namespace monitoring \
  --create-namespace \
  --set config.aws.region=ap-northeast-2
```

## Uninstall

```bash
helm uninstall aurora-database-insights-exporter --namespace monitoring
```

## Values reference

See the chart [README.md](../charts/aurora-database-insights-exporter/README.md) generated by [helm-docs](https://github.com/norwoodj/helm-docs) for a full values table.

## Reference

- [Configuring access policies for Database Insights](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/USER_PerfInsights.access-control.html): IAM actions and which APIs return sensitive data
- [Changing an AWS KMS policy for Database Insights](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/USER_PerfInsights.access-control.cmk-policy.html): KMS actions and conditions for a customer managed key
