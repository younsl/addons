# IAM

IAM policy the exporter role needs, split by the KMS key that encrypts Performance Insights on the target instances.

## Which case applies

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

## Case 1: AWS managed key (aws/rds)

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

## Case 2: customer managed key

`DecryptPerformanceInsightsData` adds `kms:Decrypt` and `kms:GenerateDataKey` on every CMK that encrypts Performance Insights on a target instance. List each key ARN in `Resource`. The conditions limit the grant to Performance Insights data read through RDS. The key policy has to delegate to IAM, which the default `Enable IAM User Permissions` statement does.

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

### Missing KMS access

Performance Insights checks the key only for sensitive data: `DescribeDimensionKeys`, `GetDimensionKeyDetails`, and `GetResourceMetrics` grouped or filtered by a sensitive dimension such as `db.user` or `db`. Since 0.2.0 the `db.user` and `db` breakdowns ride in the same `GetResourceMetrics` call as `db_load`, so without `DecryptPerformanceInsightsData` the whole call fails for every instance on a CMK. It shows as `aurora_dbinsights_up == 0` and a growing `aurora_dbinsights_pi_api_errors_total{error_kind="auth"}`.

## Reference

- [Configuring access policies for Database Insights](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/USER_PerfInsights.access-control.html): IAM actions and which APIs return sensitive data
- [Changing an AWS KMS policy for Database Insights](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/USER_PerfInsights.access-control.cmk-policy.html): KMS actions and conditions for a customer managed key
