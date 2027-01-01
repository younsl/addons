# Changelog

Notable changes to the ij CLI (the release binaries), newest first. Entries are headed by the version and its release date (KST).

## 0.2.1 (2027-01-02)

Keeps credentials out of the debug log. Upgrade if you run ij with debug logging and an MFA profile.

### Security

- Debug logging no longer prints AWS credentials. With `--log-level debug` and a profile that uses MFA, every earlier version printed the temporary access key, secret key, and session token when it opened a session or a tunnel. Delete logs kept from such runs. The credentials in them expire with the role session.
- The message about a session that stays open on AWS names the instance instead of the session ID, which contains the name of the caller.

## 0.2.0 (2027-01-02)

SSM session data is protected by a post-quantum key exchange, as the AWS API calls already were. The binaries were rebuilt at the same version with the Fixed entry below. `ij --version` of the first build prints commit c7ce931.

### Added

- Shell sessions and port forwarding negotiate the X25519MLKEM768 hybrid on the session data channel. session-manager-plugin ships with it turned off and fell back to P-256, so ij now starts the plugin with `GODEBUG=tlsmlkem=1`, appended to any `GODEBUG` already set. AWS API calls of ij and the AWS CLI negotiated the hybrid before this version too. A peer without it still gets a classical key exchange.
- A test fails the release when the AWS SDK stops offering X25519MLKEM768 first.

### Changed

- All dependencies are at their latest compatible releases. New major lines: dialoguer 0.12, dirs 7.0, nix 0.32, signal-hook 0.4, and tabled 0.22. The AWS SDK, tokio, serde_json, anyhow, and thiserror move within their current lines.

### Fixed

- `Enter ~ .` also ends the session on AWS. It used to stay open there until its idle timeout. This needs `ssm:TerminateSession`, and without it ij prints why the session stays open.

## 0.1.0 (2026-10-11)

Initial release. The binaries were rebuilt at the same version on 2027-01-01 with the Security and Changed entries below and no behavior change. `ij --version` prints the build date.

- EC2 Connect: scans AWS regions in parallel, filters instances with fuzzy search, and opens an SSM session to the selected one. Instances can be started and stopped from the picker.
- Port forwarding through SSM with the SSH-style `-L` flag, to an instance or to a remote host behind it.
- AMI Cleanup: finds unused AMIs across regions and removes them with their EBS snapshots, from the TUI tab or `ij ami-cleanup`.
- ASG Scaling: lists Auto Scaling groups across regions and changes their capacity.
- Profiles with `mfa_serial` ask for one OTP per invocation.
- `Enter ~ .` disconnects an unresponsive session.
- `ij init` writes `~/.config/ij/config.yaml` interactively.
- Binaries for Linux and macOS (amd64, arm64) with a `SHA256SUMS` file.

### Security

- aws-lc-sys (RUSTSEC-2026-0044, 0045, 0046, 0047, 0048), rustls (RUSTSEC-2026-0285, 0346, 0348, 0349), and rustls-webpki (RUSTSEC-2026-0049, 0098, 0099, 0104, 0382).
- aws-smithy-json (RUSTSEC-2026-0661), crossbeam-epoch (RUSTSEC-2026-0204), h2 (RUSTSEC-2026-0258), serde_json (RUSTSEC-2026-0649, 0650, 0659), and url (RUSTSEC-2026-0592).
- Unsound releases of anyhow (RUSTSEC-2026-0190), lru (RUSTSEC-2026-0002, 0253), rustix (RUSTSEC-2026-0486), and tokio (RUSTSEC-2026-0386).

### Changed

- ratatui 0.30 and crossterm 0.29, because ratatui 0.29 pins an unsound lru.
