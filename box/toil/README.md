# toil

[Skills](https://code.claude.com/docs/en/skills) for DevOps and Site Reliability Engineering (SRE) individual contributors (ICs), the engineers who do the hands-on work. They take repetitive work off your hands. Named after [toil](https://sre.google/sre-book/eliminating-toil/), the SRE word for manual work that grows with the service and leaves nothing lasting behind.

A skill holds only what the model cannot know by itself: conventions, site values, and guarded scripts. It loads when a task matches, or by name, such as `/toil:git-ship`. See [Install](#install).

## Install

Run in Claude Code from the root of a clone of this repository:

```console
/plugin marketplace add ./box/toil
/plugin install toil@younsl
```

Or link the clone without a marketplace. Use one way only, since an installed plugin keeps the linked one from loading:

```console
$ box/toil/scripts/install.sh
```

Both ways read the clone directly. Run `/reload-plugins` after an edit.

## Skills

- **Ship**
  - [git-ship](skills/git-ship/SKILL.md)
  - [dc](skills/dc/SKILL.md)
  - [jira-issue](skills/jira-issue/SKILL.md) ([how it works](docs/jira-issue.md))
  - [writing-style](skills/writing-style/SKILL.md)
  - [diagram](skills/diagram/SKILL.md)
- **Release**
  - [helm-bump](skills/helm-bump/SKILL.md)
  - [release-promote](skills/release-promote/SKILL.md)
  - [release-retrigger](skills/release-retrigger/SKILL.md)
- **Infrastructure**
  - [terraform-generator](skills/terraform-generator/SKILL.md)
  - [helm-chart](skills/helm-chart/SKILL.md)
  - [dockerfile-generator](skills/dockerfile-generator/SKILL.md)
  - [github-actions-generator](skills/github-actions-generator/SKILL.md)
- **Code**
  - [go-generator](skills/go-generator/SKILL.md)
  - [rust-generator](skills/rust-generator/SKILL.md)
  - [web-ui](skills/web-ui/SKILL.md)
  - [mcp-server](skills/mcp-server/SKILL.md)
- **Observe**
  - [promql-generator](skills/promql-generator/SKILL.md)
  - [falco-rules](skills/falco-rules/SKILL.md)
- **Maintain**
  - [disk-cleanup](skills/disk-cleanup/SKILL.md) ([how it works](docs/disk-cleanup.md))
  - [unfork](skills/unfork/SKILL.md) ([how it works](docs/unfork.md))
  - [superset-password-reset](skills/superset-password-reset/SKILL.md)
- **Review**
  - [performance-review](skills/performance-review/SKILL.md)

## Hooks

Both hooks run even when no skill is loaded. The first checks every Bash command before it runs.

- A raw Terraform, OpenTofu, or Terragrunt apply is denied. Use [tf-safe-apply](skills/terraform-generator/scripts/tf-safe-apply), which stops on any delete or replace the request did not name.
- Destroy and direct state changes ask first.

The second checks Helm chart templates after every Write, Edit, and Bash call. A file that gained a second resource is sent back to be split, one file per resource.

## Development

Run the checks before every commit:

```console
$ box/toil/scripts/check.sh
```

## License

[Apache License 2.0](../../LICENSE)
