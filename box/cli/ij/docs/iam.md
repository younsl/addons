# IAM Permissions

The caller needs these permissions. Leave out the features you do not use.

| Feature | Actions |
|---------|---------|
| List instances | `ec2:DescribeInstances` |
| Start and stop instances | `ec2:StartInstances`, `ec2:StopInstances` |
| Shell and port forwarding | `ssm:StartSession`, `ssmmessages:OpenDataChannel` |
| End a session with `Enter ~ .` | `ssm:TerminateSession` |
| AMI cleanup, scan | `ec2:DescribeRegions`, `ec2:DescribeImages`, `ec2:DescribeImageAttribute`, `ec2:DescribeInstances`, `ec2:DescribeLaunchTemplates`, `ec2:DescribeLaunchTemplateVersions`, `autoscaling:DescribeAutoScalingGroups`, `autoscaling:DescribeLaunchConfigurations` |
| AMI cleanup, delete | `ec2:DeregisterImage`, `ec2:DeleteSnapshot` |
| ASG scaling | `autoscaling:DescribeAutoScalingGroups`, `autoscaling:UpdateAutoScalingGroup` |

The EC2 instance needs the `AmazonSSMManagedInstanceCore` policy.

## Session policy

Covers listing, start and stop, shells, and port forwarding.

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "AllowDescribeInstances",
      "Effect": "Allow",
      "Action": "ec2:DescribeInstances",
      "Resource": "*"
    },
    {
      "Sid": "AllowStartStopInstances",
      "Effect": "Allow",
      "Action": [
        "ec2:StartInstances",
        "ec2:StopInstances"
      ],
      "Resource": "arn:aws:ec2:*:123456789012:instance/*"
    },
    {
      "Sid": "AllowSSMStartSession",
      "Effect": "Allow",
      "Action": "ssm:StartSession",
      "Resource": [
        "arn:aws:ec2:*:123456789012:instance/*",
        "arn:aws:ssm:*::document/AWS-StartInteractiveCommand",
        "arn:aws:ssm:*::document/AWS-StartPortForwardingSession",
        "arn:aws:ssm:*::document/AWS-StartPortForwardingSessionToRemoteHost"
      ]
    },
    {
      "Sid": "AllowOpenDataChannel",
      "Effect": "Allow",
      "Action": "ssmmessages:OpenDataChannel",
      "Resource": "arn:aws:ssm:*:*:session/*"
    },
    {
      "Sid": "AllowTerminateSession",
      "Effect": "Allow",
      "Action": "ssm:TerminateSession",
      "Resource": "arn:aws:ssm:*:*:session/*"
    }
  ]
}
```

To limit callers to their own sessions, see the [AWS policy examples](https://docs.aws.amazon.com/systems-manager/latest/userguide/getting-started-restrict-access-examples.html).

## OpenDataChannel deadline

From May 28, 2027, AWS rejects sessions from a caller without `ssmmessages:OpenDataChannel` or with a Session Manager plugin older than 1.2.764.0. Service control policies, permission boundaries, and the VPC endpoint policy for ssmmessages must allow the action too if they restrict Session Manager.

## Conclusion

The session policy is enough for daily use. Add the AMI and ASG actions only for people who change those resources.
