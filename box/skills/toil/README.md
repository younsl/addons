# toil

SRE [skills](https://code.claude.com/docs/en/skills) that take repetitive work off your hands. Named after [toil](https://sre.google/sre-book/eliminating-toil/), the SRE word for manual work that grows with the service and leaves nothing lasting behind.

A skill holds only what the model cannot know by itself: conventions, site values, and guarded scripts. It loads when a task matches, or by name, such as `/toil:git-ship`. See [Install](../README.md#install).

## Skills

- **Ship:** git-ship, done-check (alias dc), jira-issue, writing-style, diagram
- **Release:** helm-bump, release-promote, release-retrigger, rust-bump-rerelease
- **Infrastructure:** terraform-generator, helm-chart, k8s-manifest, dockerfile-generator, github-actions-generator
- **Code:** go-generator, rust-generator, web-ui, mcp-server
- **Observe:** promql-generator, falco-rules, api-timeout-investigation, gateway-cutover-progress
- **Maintain:** disk-cleanup, unfork, superset-password-reset

## Guard hook

The hook checks every Bash command, even when no skill is loaded.

- A raw Terraform, OpenTofu, or Terragrunt apply is denied. Use [tf-safe-apply](skills/terraform-generator/scripts/tf-safe-apply), which stops on any delete or replace the request did not name.
- Destroy and direct state changes ask first.
