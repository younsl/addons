# AGENTS.md

Guidance for coding agents working in this directory. Only non-derivable constraints and traps live
here. Features and usage are in `docs/`, indexed by `README.md`, targets in the `Makefile`, structure in `src/`.

## Overview

`ij` (Infra Janitor) is an EC2 operations CLI: SSM connect, port forwarding, AMI cleanup, ASG scaling.
Inspired by [gossm](https://github.com/gjbae1212/gossm).

Module-per-file under `src/`, 2018+ style (`foo.rs` beside `foo/`). `main.rs` stays a thin entry point —
new behavior goes in its own module, never back into `main.rs`.

## Configuration Precedence

Resolved in `Config::resolve` (`src/config.rs`), highest first:

1. `--profile` flag
2. positional argument (`ij prd`)
3. `AWS_PROFILE`
4. `aws_profile` in `~/.config/ij/config.yaml` (`$XDG_CONFIG_HOME/ij/config.yaml`, written by `ij init`)

Every setting must stay resolvable through this chain. Adding `#[arg(env = ...)]` to a clap field
bypasses it and silently reorders precedence.

## Traps

- **PTY, not a plain child process.** The SSM session runs inside a PTY with the terminal in raw mode
  so SSH-style escape sequences (`Enter ~ .` disconnect, `Enter ~ ?` help) can be intercepted before
  they reach the remote. Terminal settings must be restored on every exit path, including panics.
- **`SIGINT` and `SIGTSTP` are ignored in the parent** while a session is live, so they pass through to
  the remote shell. Handlers are restored to default after the session ends; leaving them ignored makes
  the CLI unkillable from its own terminal.
- **MFA resolves once per invocation.** STS credentials are fetched before the region scan so the user
  is prompted for a single OTP. Do not move credential resolution into the per-region scan path.
- **The session data channel belongs to `session-manager-plugin`, not to `ij`.** The plugin is built with `tlsmlkem=0`, so every spawned `aws` process gets `GODEBUG=tlsmlkem=1` from `start_session_command` (`src/session.rs`). A session started any other way silently drops to a classical key exchange. Measure the negotiated group again after a plugin upgrade.
- **Killing the plugin does not end the session on AWS.** It stays open until its idle timeout, so `Enter ~ .` also calls `terminate-session` with the ID read from the plugin banner. That call has short timeouts because the escape sequence exists for stuck connections.
- **Never log a `Command` with `{:?}`.** Its `Debug` output includes the environment, which holds the STS credentials of an MFA profile. Log it through `loggable` (`src/session.rs`). Session IDs stay out of the output too, since they hold the caller's IAM user or role session name.

## AWS Permissions

Caller needs `ec2:DescribeInstances` (all resources), `ec2:StartInstances` / `ec2:StopInstances`, `ssm:StartSession` on instances plus the `AWS-StartInteractiveCommand` (used when `shell_commands` is set), `AWS-StartPortForwardingSession`, and `AWS-StartPortForwardingSessionToRemoteHost` documents, and `ssmmessages:OpenDataChannel` and `ssm:TerminateSession` on `arn:aws:ssm:*:*:session/*`. Target instances need `AmazonSSMManagedInstanceCore`.

`ij` never calls `OpenDataChannel` itself. `session-manager-plugin` signs it with SigV4 and must use the same credentials as `StartSession`, so pass credentials to the spawned `aws` process only through `apply_auth` (`src/session.rs`).

## Prerequisites

AWS CLI v2, `session-manager-plugin` 1.2.764.0 or later, configured credentials. Rust toolchain per `rust-version` in `Cargo.toml`.
