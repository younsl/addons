# toil

Site Reliability Engineering (SRE) [skills](https://code.claude.com/docs/en/skills) that take repetitive work off your hands. Named after [toil](https://sre.google/sre-book/eliminating-toil/), the SRE word for manual work that grows with the service and leaves nothing lasting behind.

A skill holds only what the model cannot know by itself: conventions, site values, and guarded scripts. It loads when a task matches, or by name, such as `/toil:git-ship`. See [Install](../README.md#install).

## Skills

- **Ship:** git-ship, dc, jira-issue, writing-style, diagram
- **Release:** helm-bump, release-promote, release-retrigger
- **Infrastructure:** terraform-generator, helm-chart, dockerfile-generator, github-actions-generator
- **Code:** go-generator, rust-generator, web-ui, mcp-server
- **Observe:** promql-generator, falco-rules
- **Maintain:** disk-cleanup, unfork, superset-password-reset
- **Review:** performance-review

How they work, in pictures: [disk-cleanup](docs/disk-cleanup.md), [jira-issue](docs/jira-issue.md), [unfork](docs/unfork.md).

## Hooks

Both hooks run even when no skill is loaded. The first checks every Bash command before it runs.

- A raw Terraform, OpenTofu, or Terragrunt apply is denied. Use [tf-safe-apply](skills/terraform-generator/scripts/tf-safe-apply), which stops on any delete or replace the request did not name.
- Destroy and direct state changes ask first.

The second checks Helm chart templates after every Write, Edit, and Bash call. A file that gained a second resource is sent back to be split, one file per resource.
