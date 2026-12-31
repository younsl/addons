# Changelog

Notable changes to the kagent-gateway app (the container image), newest first. Entries are headed by the image version and its release date (KST).

## 0.6.1 (2026-12-30)

Every reply carries its Agent name and response time in a small footer.

### Changed

- Every reply, from one Agent or several, ends with a Slack context block such as `triage-b | Completed in 1m 6s`, or `Failed after 5m` when the run failed. The time runs from the mention or alert to the answer, waiting for a slot included. With `agentSelection: All`, the footer replaces the Agent name heading, so notifications preview the answer.
- Replies are sent as Block Kit blocks. If Slack refuses the blocks, the reply goes out as plain text with the footer as its last line.
- Long replies are shown in full instead of being folded behind "See more".

## 0.6.0 (2026-12-30)

One mention or alert can be answered by several Agents side by side.

### Added

- `spec.agentSelection` on AgentAccessPolicy. `All` sends a mention or alert to every `agentRefs` entry with a weight above `0` at once, and each Agent posts its own reply headed by its name. `Weighted` stays the default and draws one Agent as before. Needs the CRD of chart 0.8.0.
- Every Agent takes its own concurrency slot and keeps its own session in a thread. An alert group is retried on the next resend only when every Agent failed.

### Changed

- `kagent_gateway_chat_sessions` counts one session per answering Agent instead of one per thread. The number is unchanged under `Weighted`.

## 0.5.0 (2026-12-02)

Agent replies that hold a markdown table render as a native Slack table.

### Added

- A reply holding a GFM table is posted as Block Kit blocks: the first table becomes a Slack table block with a bold header row, column alignment from the delimiter row, and wrapped cells. Inline code, bold, links, and user mentions in cells keep their formatting. The text around the table stays mrkdwn in section blocks. Status lines and replies without a table are posted unchanged.
- Slack allows one table per message, so any other table, or one over 20 columns, 100 rows, or 10,000 characters, is shown as an aligned code block.
- A block payload Slack refuses is sent again as plain text, so a layout problem never costs the reader the answer.

### Changed

- The built-in `ANALYSIS_INSTRUCTIONS` and `CHAT_INSTRUCTIONS` ask for one markdown table for tabular data instead of forbidding tables. Deployments that override them keep their own wording.
- [kube](https://github.com/kube-rs/kube) 5.2.0 and k8s-openapi 0.29.0 (Kubernetes API v1_33). The image is rebuilt at the same version.
- TLS 1.3 handshakes offer the hybrid post-quantum key exchange X25519MLKEM768 first (rustls `prefer-post-quantum`). Peers without it fall back to X25519 with no extra round trip. The image is rebuilt at the same version.
- [kube](https://github.com/kube-rs/kube) 5.3.0 (from 5.2.0). The image is rebuilt at the same version.

### Security

- serde_json 1.0.157: stack overflow when parsing a Value from untrusted input (RUSTSEC-2026-0650), RawValue from a Map skipping JSON validation (RUSTSEC-2026-0649), and a non-UTF-8 error message from a `bool` map key (RUSTSEC-2026-0659). The image is rebuilt at the same version.

## 0.4.1 (2026-11-25)

The typing indicator shows the agent's real progress instead of a generic "working" label.

### Fixed

- In channel threads Slack showed the indicator only as a generic "\<App> working" label. The text now also goes out as the `loading_messages` entry, which Slack renders as the custom line.
- The status moved only every `CHAT_STATUS_INTERVAL`, so a turn of 5 to 15 seconds ended before its first refresh. Progress is now checked every second, and a change in the task state or running tools is shown on the next check. An unchanged status still refreshes every `CHAT_STATUS_INTERVAL`.
- Tools a model calls in parallel are all counted instead of only the last one. The indicator names the first tool and counts the rest, and the status message lists up to three.

### Changed

- Every indicator line reads `{agent} {phrase} ({elapsed}) {emoji}` with one emoji tied to the phase (⏳ queued, 🚀 or 🚨 starting, 💬 or 🔍 working, 🔧 tools running, 🤔 unknown state). The queued line names the agent too.
- Slack refuses an indicator line of 51 characters or more with `invalid_arguments`, which left only the queued line up. Lines stay under 50 characters: the elapsed time is dropped first, then the tool name is cut with `…`.

## 0.4.0 (2026-11-25)

A mention is answered under Slack's native typing indicator instead of a status reply rewritten in place.

### Added

- The mention path shows Slack's typing indicator under the thread (`assistant.threads.setStatus`) while the agent works, and posts the answer as one fresh reply that clears it. Nothing lands in channel history during the turn, and the answer carries no "(edited)" label. The method needs only `chat:write`.
- The status names the tool the agent is running, read from the tool call parts kagent records in the task (1.0 and 0.x metadata keys). The legacy status message shows it too.
- `CHAT_STATUS_STYLE` (`assistant` by default, or `message`) selects the indicator or the legacy status message. A turn Slack refuses the indicator on falls back to the status message.

### Changed

- The default mention status moves from a rewritten status reply to the typing indicator. Set `CHAT_STATUS_STYLE=message` to keep the previous behavior.
- The indicator is refreshed at least every 60s, also while the turn waits for a slot, because Slack drops it two minutes after the last call.

## 0.3.1 (2026-11-18)

Dependency update for RUSTSEC advisories. No behavior change.

### Security

Only the crates with an advisory move, so the lockfile stays close to 0.3.0.

- url 2.5.9 (RUSTSEC-2026-0592), released after the first build of this version, so the image is rebuilt at the same version.
- rustls 0.23.46 (RUSTSEC-2026-0285, 0346, 0348, 0349), rustls-webpki 0.103.17 (RUSTSEC-2026-0382), webpki-roots 1.0.12 (RUSTSEC-2026-0381).
- tokio 1.54.1 for its unsound warning (RUSTSEC-2026-0386).
- The unmaintained warning for unsafe-libyaml remains, as it has no replacement release.
