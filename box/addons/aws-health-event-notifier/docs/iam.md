# IAM permissions

The daemon needs read access to the AWS Health API. Attach the policy of its operation mode to the role associated with the ServiceAccount. [EKS Pod Identity](https://docs.aws.amazon.com/eks/latest/userguide/pod-identities.html) is strongly recommended over IRSA.

## Account mode

The default. The second statement names the account in the message header.

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "AwsHealthRead",
      "Effect": "Allow",
      "Action": [
        "health:DescribeEvents",
        "health:DescribeEventDetails",
        "health:DescribeEventTypes",
        "health:DescribeAffectedEntities"
      ],
      "Resource": "*"
    },
    {
      "Sid": "AccountIdentityForMessageHeader",
      "Effect": "Allow",
      "Action": [
        "sts:GetCallerIdentity",
        "iam:ListAccountAliases"
      ],
      "Resource": "*"
    }
  ]
}
```

## Organization mode

> Available since app version 0.5.0.

The role lives in the delegated administrator account. No role is needed in the member accounts.

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "AwsHealthOrganizationRead",
      "Effect": "Allow",
      "Action": [
        "health:DescribeEventsForOrganization",
        "health:DescribeAffectedAccountsForOrganization",
        "health:DescribeEventDetailsForOrganization",
        "health:DescribeAffectedEntitiesForOrganization",
        "health:DescribeEventTypes",
        "organizations:ListAccounts"
      ],
      "Resource": "*"
    }
  ]
}
```

This role reads the health events and resource identifiers of every account in the organization, so associate it with this ServiceAccount only. ListAccounts also supplies the account names in messages. If it fails, messages show account IDs.

## Support plan

The AWS Health API requires a [Business Support+, Enterprise Support, or Unified Operations plan](https://docs.aws.amazon.com/awssupport/latest/user/aws-support-plans.html) on the account the pod runs in. See [Getting started with the AWS Health API](https://docs.aws.amazon.com/health/latest/ug/health-api.html).
