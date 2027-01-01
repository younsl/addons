---
name: terraform-generator
description: Write Terraform and Terragrunt code for AWS following the user's state, layout, IAM, and tagging conventions.
when_to_use: Creating or changing infrastructure code, modules, IAM policies, security group rules, or tags, e.g. "테라폼 작성", "IAM 정책 추가", "SG 인바운드 룰 추가", "모듈 개선", "terragrunt.hcl 추가", "리소스 정리", "시크릿 삭제", "시크릿 이름 변경". Plan and apply run only when the user asks. Not for NodePool, EC2NodeClass, other Kubernetes YAML, or Helm chart values (use helm-chart).
argument-hint: "[resource or module]"
license: Apache-2.0
compatibility: terraform or OpenTofu 1.10+, terragrunt 1.x when the repo uses it
metadata:
  version: "2.6.0"
  category: generator
  related: dc git-ship helm-chart
allowed-tools: Bash(terraform fmt *) Bash(terraform init -backend=false*) Bash(terraform validate*) Bash(tofu fmt *) Bash(tofu init -backend=false*) Bash(tofu validate*) Bash(terragrunt hcl fmt*) Bash(terragrunt hcl validate*) Read Write Edit Grep Glob
user-invocable: true
disable-model-invocation: false
---

# Terraform

General practice (pinned providers, variable validation, encryption at rest, least privilege) applies without restating it. Comments follow the global Code Comments rule. Commands below say `terraform`, run `tofu` instead where only OpenTofu is installed.

## Layout And State

- Follow the repo's existing layout first; Terragrunt repos keep one `terragrunt.hcl` per environment and resource, shared pieces under the repo's common-resource directory
- `required_version >= 1.10.0`; S3 backend with `use_lockfile = true` and `encrypt = true`, no DynamoDB lock table
- Names: `${project}-${environment}-${resource}`, lowercase with hyphens

## IAM

- Each service owns its policies under its own directory; never attach another service's policy even when the permissions match, copy the needed statements instead
- `Sid` names the feature that needs the permission
- Policy `description` is a complete English sentence without `/` or parentheses (`Allows the merchant service to read its secrets.`, not `pay/merchant (secret)`)

## Security Groups

- Inbound from a workload in another VPC on the same transit gateway, including VPCs in other accounts sharing it through RAM, references the source security group with `referenced_security_group_id`, never the source VPC or subnet CIDR. A CIDR source admits every address in the range, a reference admits only that workload
- A cross-VPC reference needs `security_group_referencing_support = "enable"` on the transit gateway and on the VPC attachments of both sides. Check them before writing the rule, and land the enablement as its own change first
- Transit gateway referencing covers inbound rules only. Outbound rules toward another VPC keep a destination CIDR
- A CIDR source remains only where a reference cannot reach: another region or transit gateway peering, VPN or Direct Connect, external addresses. Then the narrowest range that covers the source, never the whole VPC CIDR
- One `aws_vpc_security_group_ingress_rule` per source with a `description` naming the source workload, never inline `ingress` blocks

## TLS Endpoints

- ALB `HTTPS` and NLB `TLS` listeners set `ssl_policy = "ELBSecurityPolicy-TLS13-1-2-Res-PQ-2025-09"` explicitly. Omitting it outside the console gives `ELBSecurityPolicy-2016-08`, which has no post-quantum key exchange
- API Gateway Regional and private APIs and domains use `SecurityPolicy_TLS13_1_2_PFS_PQ_2025_09`, which also needs an endpoint access mode. Edge-optimized endpoints have no post-quantum policy, and API Gateway reaches its backend over TLS 1.2 only, so both are reported as classical links
- CloudFront negotiates the hybrid on TLS 1.3 without a setting. The viewer policy keeps TLS 1.3 allowed
- A listener whose callers are external partners changes policy as its own change, after their TLS versions and ciphers are checked in the access log

## Tags

- Issue key and description tags on every resource that supports them, using the repo's tag key convention. An unknown issue key is asked for, never invented
- The agreed tags go in with the first version of a resource, never as a follow-up. A unit that is copied, moved, or renamed from an older one counts as new, and it gets them even when the original had none
- The tag keys are read from recent sibling units in the same repo before writing, never recalled or guessed. Organization-specific keys stay out of this skill and every other public file
- Adding tags never touches an attribute that forces replacement, such as the `description` of an IAM policy
- Tag values only use letters, digits, spaces, and `_ . : / = + - @`; no parentheses or commas (apply fails although plan passes)
- EC2 instances with instance metadata tags enabled cannot have `/` in tag keys; replace it with `:`
- `karpenter.sh/discovery` goes on subnet and security group tags only, never in module-wide `tags` that reach node launch templates

## EKS

- kube-proxy add-on `configuration_values` sets `mode` explicitly to `iptables` or `nftables`, never `ipvs` (deprecated) and never left to the default (flips to nftables upstream). nftables only when every node runs Linux 5.13+ and VPC CNI v1.23.0+, and after testing anything that reaches a NodePort through `localhost`
- Node AMIs are AL2023 or Bottlerocket (cgroup v2), never Amazon Linux 2
- Karpenter interruption queue comes from the `terraform-aws-modules/eks` `karpenter` submodule (`enable_spot_termination = true`: SQS queue, queue policy, EventBridge rules for Spot interruption, rebalance, state change, AWS Health, capacity reservation interruption). Its `queue_name` output feeds Karpenter `settings.interruptionQueue`. No Node Termination Handler resources alongside it (the only exception is defined in helm-chart)
- The v21 `karpenter` submodule authenticates through Pod Identity, so the cluster runs the `eks-pod-identity-agent` add-on

## Secrets Manager

- A secret is always deleted with a recovery window of exactly 7 days: `recovery_window_in_days = 7` in code, `--recovery-window-in-days 7` on the CLI. Never the 30 day default, another length, or `--force-delete-without-recovery`
- A secret cannot be renamed. A rename creates the new name with the same value, moves every reader to it, and deletes the old name only after each reader is confirmed on the new one
- Secret values never appear in output, command arguments, or code. Compare an old and a new value by equality only

## Execution

- Plan, apply, and destroy run only on explicit request; otherwise hand the exact command to the user
- Applies run only through `scripts/tf-safe-apply` in this skill: it saves the plan, stops on any delete or replace whose address was not passed with `--allow-delete`, applies exactly that plan, and requires a clean plan afterwards. Never a raw `apply`, `-auto-approve`, or `destroy`
- `--allow-delete` lists only addresses the request asked to remove. A stop on anything else is fixed in code or state, not allowed through
- Removal work destroys first, then deletes the code, in that order

## Validation

- Every new, copied, moved, or renamed unit or resource in the diff sets the repo's agreed tags. A unit without them is listed and fixed before the commit, and a module that drops the `tags` input for a taggable resource is reported
- The plan shows the agreed tags on every taggable resource it creates, including IAM roles, policies, and EKS Pod Identity associations
- After a secret deletion, `aws secretsmanager describe-secret` shows a `DeletedDate`, and the deletion call returned a date 7 days ahead
- Every `HTTPS` or `TLS` listener in the diff names a `PQ` policy, and the dc handshake passes on the endpoint after rollout
- `terraform fmt -check -recursive`, plus `terragrunt hcl fmt --check` in Terragrunt repos (never `hclfmt`, removed in Terragrunt 0.90)
- `terraform init -backend=false` then `terraform validate` in each touched root module
- Terragrunt units use offline `terragrunt hcl validate`. Errors that an untouched sibling unit also reports come from `root.hcl` and are not new
- `terragrunt validate` inits the real backend, so it needs credentials and is not an offline check
- `tf-safe-apply --plan-only` exits 0 before any apply, and the post-apply plan reports no changes
