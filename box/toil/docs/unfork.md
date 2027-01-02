# How unfork works

The [unfork skill](../skills/unfork/SKILL.md) deletes personal GitHub forks that no longer serve an open pull request. This page explains its parts and decisions to anyone who runs or changes it.

## Background

A fork usually exists for one pull request. Upstream sometimes lands the same change through another pull request, so yours stays open and keeps the fork alive for nothing. The skill finds that case, closes the pull request, and then removes the fork on GitHub and on disk.

## Architecture

<a href="assets/unfork-architecture.svg"><img src="assets/unfork-architecture.png" alt="One script checks first, then closes pull requests and deletes forks" width="760"></a>

- **Claude Code** runs the script and reads the code behind each lead. It never closes or deletes anything by hand.
- **[unfork.sh](../skills/unfork/scripts/unfork.sh)** finds the forks, pull requests, and clones, applies the keep conditions, and makes every change.
- **[landed.py](../skills/unfork/scripts/landed.py)** compares each open pull request with the current base branch. It only reads.

## Flow

<a href="assets/unfork-flow.svg"><img src="assets/unfork-flow.png" alt="A fork is deleted only after nothing depends on it" width="760"></a>

1. **List:** collect the forks of the logged in account, its open pull requests, and the local clones.
2. **Compare:** check whether each change is already in the upstream base branch.
3. **Protect:** set aside forks named with `--keep` and forks whose clone holds unpublished work. Their pull requests stay open too.
4. **Close:** close the pull requests that have proof, with a one-line comment that links the evidence when there is a link.
5. **Delete:** when no pull request is left open from or into the fork, delete it on GitHub first, then its worktrees and clone. If the GitHub delete fails, the local files stay.

## Proof and leads

The script closes a pull request on its own only with proof. Everything weaker is printed as a lead.

- **Proof:** every changed hunk is in the current base branch and its old form is gone, or merging would change nothing in the current base commit.
- **Lead:** only part of the change is there, later commits touched the same lines or files, the linked issue is closed, a merged pull request mentions it, it conflicts with the base branch, or the comparison could not finish.

Claude Code checks a lead by reading the pull request against the current upstream code. If one merged change covers all of it, a second run closes the pull request:

```bash
unfork.sh --handled <pull request url> <merged pull request or commit url>
```

The script refuses a pull request given as evidence when it is not merged. It does not verify a commit URL.

## Limits

- A fix made in other files leaves no lead, so it takes a search of merged upstream pull requests to find it.
- A closed pull request cannot be reopened after its fork is deleted.
- Forks owned by an organization and repositories that are not forks are never touched.
