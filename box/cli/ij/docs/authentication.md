# Authentication

ij uses the profiles in `~/.aws/config`, including IAM Identity Center (SSO) ones. Sign in with `aws sso login` first when the profile uses SSO.

## Profile selection

The first match wins:

1. `--profile` flag
2. Positional argument (`ij prod`)
3. `AWS_PROFILE`
4. `aws_profile` in the [config file](configuration.md#config-file)
5. The default profile

## MFA

A profile with both `role_arn` and `mfa_serial` is detected automatically. ij asks for the one-time password once per run, calls STS AssumeRole, and uses the temporary credentials for the scan and for the session. The AWS CLI does not ask again.

```ini
[profile prod]
region = ap-northeast-2
role_arn = arn:aws:iam::123456789012:role/admin
source_profile = default
mfa_serial = arn:aws:iam::123456789012:mfa/your-device
```

These credentials stay in memory, so the next run asks again. Other profiles use the standard provider chain.

## Conclusion

Name a profile and ij handles the rest, with one MFA prompt per run at most.
