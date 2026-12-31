# skills

[Claude Code](https://code.claude.com/docs/en/overview) plugin marketplace with one plugin, [toil](toil), a set of Site Reliability Engineering (SRE) skills.

## Install

Run in Claude Code from a clone of this repository:

```console
/plugin marketplace add ./box/skills
/plugin install toil@younsl
```

To load edits without reinstalling, link the clone instead and run `/reload-plugins`:

```console
$ box/skills/scripts/install.sh
```

## Development

Run the checks before every commit:

```console
$ box/skills/scripts/check.sh
```

## License

[Apache License 2.0](../../LICENSE)

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
