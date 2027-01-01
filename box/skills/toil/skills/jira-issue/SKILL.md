---
name: jira-issue
description: Create, fill, link, and close Jira work items with the team four-section issue template via acli and ADF, measuring story points from session time and always assigning the most related epic whose period matches the work date.
when_to_use: Requests such as "<PROJECT>- 이슈 발행", "이 작업에 대한 이슈 만들고 SP 0.25 할당", "[결과] 섹션 작성", "완료처리", "진행중으로 표시", "에픽 연결", "에픽 잘못 할당된 이슈 수정", "유사 이슈 링크", or any request to record the current work, MR, or commit in Jira. Not for commits, pushes, or MRs (use git-ship) or prose rules outside Jira fields (use writing-style).
argument-hint: "[issue-key] [SP]"
license: Apache-2.0
compatibility: Requires acli authenticated to Jira and site values in ~/.zshrc.local; mcp-atlassian optional for web links, transition names, and epic changes
metadata:
  version: "1.3.1"
  category: action
  related: writing-style git-ship
allowed-tools: Bash(*/jira-issue/scripts/worktime.py *) Bash(acli *) Bash(echo *) Bash(git log *) Bash(git diff *) Bash(git show *) Bash(glab mr view *) Read Write Grep mcp__mcp-atlassian__jira_get_transitions mcp__mcp-atlassian__jira_update_issue
user-invocable: true
disable-model-invocation: false
---

# Jira Issue

## Contents

- [Site Values](#site-values)
- [Story Points](#story-points)
- [Epic](#epic)
  - [Period check](#period-check)
  - [Relatedness](#relatedness)
  - [Existing items](#existing-items)
- [Output Requirements](#output-requirements)
- [Tooling Reference](#tooling-reference)
- [Validation](#validation)

## Site Values

Site-specific values live in `~/.zshrc.local` (untracked), never in this file. Read them with `echo $VAR`; ask for all unset values in one question.

| Variable | Meaning | Example |
|----------|---------|---------|
| `JIRA_SITE` | Site host for browse URLs `https://$JIRA_SITE/browse/KEY` | `example.atlassian.net` |
| `JIRA_PROJECT` | Project key | `OPS` |
| `JIRA_ISSUE_TYPE` | Default work item type (case sensitive) | `Task` |
| `JIRA_PATCH_ISSUE_TYPE` | Type for patch/upgrade work | `Patch` |
| `JIRA_SP_FIELD` | Story point custom field id (required on create) | `customfield_10000` |
| `JIRA_ASSIGNEE` | Assignee email (`@me` resolves wrongly) | `user@example.com` |
| `JIRA_DEFAULT_EPIC` | Fallback epic for routine operational work, held to the same period check | `OPS-100` |

## Story Points

SP 1 equals 8 hours of actual work. The SP or hours the request names win. Otherwise `scripts/worktime.py` (in this skill's base directory) measures the hours from the Claude Code session logs and converts them.

```bash
worktime.py --match 'OPS-1234|feature-branch-name' --since 2027-01-04 --until 2027-01-05
```

| SP | Hours |
|----|-------|
| 0.062 | 0.5 |
| 0.125 | 1 |
| 0.25 | 2 |
| 0.5 | 4 |
| 1 | 8 |
| 2+ | 16 or more, suggest splitting into separate items |

- `--match` names this work only: issue key, branch, or a component nothing else touched in that period. A product or shared resource name also counts other work and inflates the hours
- `--since` and `--until` are the days the work was done. When `turns` or `sessions` looks too high for the work, narrow the expression and measure again
- Pauses over 5 minutes are left out, and hours between two rows take the lower one
- Anything under 30 minutes rounds up to 30 minutes, SP 0.062. No item gets a lower SP or 0
- Size never raises the SP. Diff lines, file count, and the number of repos, environments, or MRs say little about time, since most of it is generated or repeated
- Work outside Claude Code (meetings, consoles) is not in the logs, so hours the user gives are added or used instead
- When no session matches, a single small change is 0.062, and anything larger is asked. SP 1 or more always needs measured or stated hours
- The report shows the hours next to the SP, e.g. `2.9 hours, SP 0.25`

## Epic

Every work item gets an epic. It must pass the period check first, and the most related one wins among those that pass.

### Period check

- The work date decides: today for new work, or the day the work was actually done when it is recorded later. Take today from `date`, never from memory
- A period in the epic name must contain the work date. A name without a period always passes

| Period in the name | Covers |
|--------------------|--------|
| `271Q`, `27.1Q`, `2027 Q1`, `27년 1분기` | 2027-01-01 to 2027-03-31 (two-digit year, then quarter) |
| `2026 하반기`, `26H2` | 2026-07-01 to 2026-12-31 |
| `2027`, `27년` | 2027-01-01 to 2027-12-31 |

- An open status proves nothing, since epics of past quarters often stay open. A past or future period rules the epic out even when its topic fits best, when similar issues sit under it, or when it is `JIRA_DEFAULT_EPIC`
- A recurring epic is replaced by its edition for the work date: work in 2027 Q1 goes to `271Q Operations`, not to `264Q Operations`

### Relatedness

- Candidates are all open epics of the project, read fresh for each request. Recorded past work also considers closed epics of its period
- The epic whose goal the work advances wins, judged on summary and description. A shared keyword or service name alone is not a match
- Parents of recent similar issues support a choice but never decide it, because an earlier assignment can be wrong
- A specific epic beats a general operations epic. `JIRA_DEFAULT_EPIC` is used only for routine work that no specific epic covers
- When nothing passes both checks, or two epics fit equally well, ask once with two or three candidates and a recommendation. Never create the item without an epic, and never pick a wrong period to fill the field
- An epic the user names is used as is, except that a period mismatch is confirmed before assigning

### Existing items

- Any edit or close also checks the epic. A missing one is assigned by the same rules
- A wrong period or topic is reported with the proposed replacement, and changed only when the user asked to fix epics or agrees

## Output Requirements

- Title: plain text, no square brackets; patch or upgrade titles append the purpose in parentheses, e.g. `alloy chart 1.2.0 upgrade (CVE response)`
- Body sections, in order, as literal bracket headers: `[문제점 & 작업배경]`, `[작업 후 기대효과]`, `[작업 내용]`, `[결과]`
- `[결과]` stays empty at creation; fill it only when asked or when closing, from the actual MR, commits, or measurements
- Each section: single-level bullets, short sentences; no nested bullets
- Concise by default: at most 3 bullets per section, each one short sentence on one topic; upstream changelog items and per-fix effects collapse to a category summary (`watcher, 재시도 결함 수정 누적`), never an enumerated list, with the full list left to the MR; verification reads `검증 통과` without naming each command
- Shrink requests (`N%로 축소`) measure the original and rewritten body in characters and report both
- Comments follow the same single-level bullets, and bold text never wraps a code span (both render as raw text in comments)
- Source material: the request text, current diff, MR, or pasted text; never invent numbers
- Title and body prose follow writing-style, and never contain github.com URLs in title or body
- Upper-case hyphen-number tokens that are not issue keys (`UTF-8`, `A2A-1`, `CVE-2025-1234`) are written as `utf-8`, `A2A1`, `cve-2025-1234` to avoid auto-linking
- Report the issue key, full browse URL, type, SP, epic, and status. The epic comes with its name, its period against the work date, and a one-line reason

## Tooling Reference

| Task | Command / rule |
|------|----------------|
| Create | `acli jira workitem create --from-json <file>`; keys `projectKey`, `type`, `summary`, `assignee`, `description` (ADF), `additionalAttributes.<SP field>`, `parentIssueId` (epic), `labels` |
| Edit body | `acli jira workitem edit --from-json <file> --yes` with `{"issues":["KEY"],"description":{ADF}}`, which replaces the whole body, so rebuild it from `view KEY --fields description --json` keeping the other sections; without `--yes` it hangs |
| Open epics | `acli jira workitem search --jql "project = $JIRA_PROJECT AND hierarchyLevel = 1 AND statusCategory != Done ORDER BY updated DESC" --fields "key,summary,status" --paginate --csv`. `issuetype = Epic` returns nothing on a site that renamed the type |
| Similar issues | The same search with `hierarchyLevel = 0 AND parent is not EMPTY AND text ~ "<topic>"`. Search rejects the `parent` field, so read it per issue with `view KEY --fields "parent" --json` |
| Change epic | MCP `jira_update_issue` with `fields` `{"parent": "<epic key>"}`, since `acli jira workitem edit` has no parent field |
| Status | `acli jira workitem transition --key KEY --status "<exact status name>" --yes`; take the name from MCP `jira_get_transitions` (`view` shows only the current status), or ask when MCP is unavailable, never guess |
| Assign | `acli jira workitem assign --key KEY --assignee $JIRA_ASSIGNEE` |
| Blocks link | `acli jira workitem link create --out <blocked> --in <blocker> --type Blocks --yes`; the success message prints the pair reversed |
| Web link | MCP `jira_create_remote_issue_link` (acli has none) |
| Similar-issue link | `acli jira workitem link create --out KEY --in OTHER --type Relates --yes`, type names from `acli jira workitem link type` |

- Description is always ADF JSON written to a scratchpad file; markdown is stored as raw text
- Bracket headers are plain ADF text nodes in paragraphs; MCP markdown paths strip the brackets
- Links inside ADF use a `link` mark on the keyword text, never a raw URL

## Validation

- `acli jira workitem view KEY --fields description --json` shows the four bracket headers as text nodes
- SP and assignee are set on the created item, and the SP equals the measured or stated hours converted with the table
- `view KEY --fields "parent" --json` shows a parent with `hierarchyLevel` 1, and any period in its name contains the work date
- A Blocks link reads `blocks <blocked>` on the blocker in `acli jira workitem link list --key <blocker> --json`, not just in the create message
