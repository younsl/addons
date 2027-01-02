---
name: git-ship
description: Commit, push, branch, and open or update a GitLab MR or GitHub PR in one pass, following repo branch policy and the user's MR body conventions.
when_to_use: Short requests in Korean or English to commit, push, branch, or open an MR or PR, and to update or shrink an open MR description, e.g. "커밋 푸시", "MR 생성". Not for tag-based re-releases (use release-retrigger) or verification without shipping (use dc).
argument-hint: "[context for 진행배경]"
license: Apache-2.0
compatibility: Requires git plus glab (GitLab) or gh (GitHub), authenticated
metadata:
  version: "1.3.0"
  category: action
  related: dc writing-style diagram release-retrigger
allowed-tools: Bash(git *) Bash(glab *) Bash(gh *) Read Edit Grep Glob
user-invocable: true
disable-model-invocation: false
---

# Git Ship

Turn a one-line ship request into commit, push, and MR/PR with no follow-up questions.

## Request Mapping

| Request | Scope |
|---------|-------|
| 커밋 / 커밋만 | Commit only |
| 커밋 푸시 / 푸시 | Commit + push to current branch |
| 별도 브랜치에 커밋 푸시 / (별도 브랜치에서 진행) | New branch from default branch + commit + push |
| MR 생성 / MR 제출 / MR 올려 / PR 생성 | Above + open MR (create a branch first if on default branch) |
| MR 업데이트 / MR 내용 업데이트 | Rewrite description of the open MR for this branch |
| MR 분량 N%로 축소 | Rewrite description per the `writing-style` length rule |

## Constraints

- Repo rules win: read the repo `AGENTS.md`/`CLAUDE.md` and project memory for branch policy (direct push vs MR) and commit format before anything else
- The commit holds only the current task's paths regardless of what is already in the index (pathspec commit, `--amend --only`), so other sessions' staged files stay staged; never `git add -A`, never sweep unrelated changes or other people's edits
- Files made only for the MR or PR body (diagrams, screenshots, SVG sources) never enter a commit, under `docs/` or anywhere else. `docs/` changes ship only when the request asks for documentation or a repo rule requires it for this change, and earlier commits that hold such images are not a reason to add more
- Commit subject and MR/PR title: `<type>(<scope>): <message>`, after any prefix the repo requires, in the language of recent `git log`
- Breaking change: `<type>(<scope>)!: <message>`, always. It is breaking when upgrading without config changes alters or removes existing behavior. The body says what breaks and how to keep it
- A convention that puts a ticket key in the subject applies to every commit, docs commits included
- Public OSS commit bodies are plain English full sentences covering the problem, the change, and the effect on users
- Commit wording distinguishes a fix for something missing from a new addition
- No `Co-Authored-By`, Claude session trailers, or tool attribution in commits or MR bodies
- Branch name: `<type>/<short-kebab-topic>` (`feat/`, `fix/`, `chore/`, `docs/`, `refactor/`, `bump/`)
- A new branch is pushed with `git push -u origin <branch>` so it tracks its own remote branch, not the default branch it was cut from
- Never push to the default branch when repo policy requires MR
- Push denied by permissions: print the exact command for the user, then continue with the remaining steps
- Run the `dc` gate for the changed file types (code, Helm, Terraform, Kubernetes YAML) before pushing; commit-only requests and docs-only changes skip it

## MR / PR Body

- GitLab remote uses `glab mr create --remove-source-branch --yes` targeting the default branch; GitHub uses `gh pr create`
- Title: conventional prefix kept, rest in the language of recent MR titles (Korean for internal GitLab repos)
- Sections in order for internal GitLab MRs: `## 진행배경`, `## 변경사항`, `## 기타사항`. GitHub PRs on public repos use the repo PR template, else `## Background`, `## Changes`, `## Notes`. Add `## 테스트 결과` only for substantial verification output, `## 로드맵` only for future plans
- Each section 1 to 3 bullets; why over what; no file-by-file or permission-by-permission listing
- Improvement or hardening MRs use `## 개선사항` (`## Improvements` on public PRs) in place of the changes section, each bullet `- topic: description`, and the commit body bullets use the same form
- Refactor MRs put the change bullets and the main versus branch result table in two separate `<details>` blocks under the changes section
- Terraform MRs and PRs, every one that touches `*.tf` or Terragrunt units except formatting-only changes, embed one infrastructure diagram drawn with the `diagram` skill at the top of the changes section, so a reviewer sees what the plan touches and where it sits before reading HCL. The image is an uploaded attachment, never a committed file. Where the host has no upload API (GitHub), the PR opens without the image and the report gives the local PNG path for the user to drag in
- UI MRs embed one screenshot per scenario (trigger, in progress, done, failure) from the entry point users actually use, every entry point of a shared component, and the denied view of permission-gated UI
- Public OSS PRs link claims about repo code to commit-SHA permalinks with line anchors. When the contribution guide asks for an issue first, the issue exists before the PR
- If the user states context in the request ("~하는 작업이야", "기타사항에 ~ 언급"), it goes verbatim in meaning into 진행배경 or 기타사항
- Follow-up MR spawned by another MR: 진행배경 opens with that MR's link and why it ships now
- Every upstream PR and issue named in the body is a markdown link to its page, `[<owner>/<repo>#1234](https://github.com/<owner>/<repo>/pull/1234)`, never a bare `#1234` that the internal host resolves to its own PR
- `writing-style` rules apply

## MR Update Rules

- Fetch the current remote description first and merge; preserve user-added screenshots and paragraphs
- After any push to a branch with an open MR, sync the description if the change alters what it claims, including redrawing the Terraform diagram when the set of changed resources moves; skip for pure formatting commits

## Validation

- `git status --short` shows no leftover task files; unrelated files untouched, other sessions' staged files still staged
- `git log -1 --format=%B` matches convention, no trailers besides `Signed-off-by`
- `!` is in the subject if and only if the change is breaking
- `git rev-parse @{u}` equals `HEAD` after push
- `git diff --name-only origin/<default>...HEAD` lists only files the change itself needs, with no image or `docs/` file that exists just for the MR body
- A Terraform MR or PR body embeds the diagram as an uploaded attachment, or the report gives its local PNG path
- Final report: branch, commit subject, full MR/PR URL
