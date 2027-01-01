#!/usr/bin/env python3
"""Tell whether the change of an open pull request already landed upstream on its own.

stdin:  TSV rows "<pull request url>"
stdout: TSV rows "<pull request url>\t<verdict>\t<evidence urls>\t<note>"
        landed     every hunk is in the current base branch, its old form is gone
        partial    some hunks are in the base branch
        candidate  a commit merged later edits the same lines
        touched    a commit merged later edits the same files, no line in common
        none       no later commit on the same files
        unchecked  the comparison could not be completed
"""

import json
import re
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import quote

MAX_FILES = 100
MAX_COMMITS = 20
MAX_EVIDENCE = 3
REQUESTS = ThreadPoolExecutor(max_workers=12)
PR_URL = re.compile(r"^https://github\.com/([^/]+/[^/]+)/pull/(\d+)$")


class Unchecked(Exception):
    pass


def gh(path, raw=False, missing_ok=False):
    cmd = ["gh", "api", path]
    if raw:
        cmd += ["-H", "Accept: application/vnd.github.raw"]
    try:
        done = subprocess.run(
            cmd, capture_output=True, stdin=subprocess.DEVNULL, timeout=60
        )
    except subprocess.TimeoutExpired:
        raise Unchecked(f"timed out: {path}")
    if done.returncode != 0:
        if missing_ok and b"HTTP 404" in done.stderr:
            return None
        raise Unchecked(f"request failed: {path}")
    text = done.stdout.decode("utf-8", "replace")
    return text if raw else json.loads(text)


def hunks(patch):
    """Split a patch into (before, after, removed, added) line lists."""
    result = []
    for line in patch.split("\n"):
        if line.startswith("@@"):
            result.append(([], [], [], []))
        elif not result or line.startswith("\\"):
            continue
        else:
            before, after, removed, added = result[-1]
            mark, text = line[:1], line[1:].rstrip()
            if mark != "+":
                before.append(text)
            if mark != "-":
                after.append(text)
            if mark == "-":
                removed.append(text)
            elif mark == "+":
                added.append(text)
    return result


def contains(lines, block):
    size = len(block)
    return size > 0 and any(
        lines[i : i + size] == block for i in range(len(lines) - size + 1)
    )


def significant(removed, added):
    """Drop short lines: two edits sharing only a brace or a flag prove nothing."""
    return {
        text
        for lines, minimum in ((removed, 6), (added, 12))
        for text in (line.strip() for line in lines)
        if len(re.findall(r"\w", text)) >= minimum
    }


def check(url):
    match = PR_URL.match(url)
    if not match:
        raise Unchecked("not a github.com pull request")
    repo, number = match.groups()
    pr = gh(f"repos/{repo}/pulls/{number}")
    base = quote(pr["base"]["ref"], safe="")
    if pr["changed_files"] == 0:
        return "none", [], "empty pull request"
    if pr["changed_files"] > MAX_FILES:
        raise Unchecked(f"{pr['changed_files']} changed files")
    files = gh(f"repos/{repo}/pulls/{number}/files?per_page=100")

    def base_state(item):
        path = quote(item["filename"])
        return (
            gh(f"repos/{repo}/contents/{path}?ref={base}", raw=True, missing_ok=True),
            gh(
                f"repos/{repo}/commits?path={path}&sha={base}"
                f"&since={pr['created_at']}&per_page=30"
            ),
        )

    total = present = 0
    exact = True
    changed = {}
    later = Counter()
    for item, (content, commits) in zip(files, REQUESTS.map(base_state, files)):
        name = item["filename"]
        patch = item.get("patch")
        lines = None if content is None else [x.rstrip() for x in content.split("\n")]
        if item["status"] == "removed":
            total += 1
            present += lines is None
        elif patch is None or item["status"] == "renamed":
            exact = False
        for before, after, removed, added in hunks(patch or ""):
            changed.setdefault(name, set()).update(significant(removed, added))
            if item["status"] == "removed":
                continue
            total += 1
            if lines is not None and contains(lines, after):
                present += item["status"] == "added" or not contains(lines, before)
        later.update(c["sha"] for c in commits)

    shared = Counter()
    links = {}
    shas = [sha for sha, _ in later.most_common(MAX_COMMITS)]
    commits = REQUESTS.map(lambda sha: gh(f"repos/{repo}/commits/{sha}"), shas)
    for sha, commit in zip(shas, commits):
        for item in commit.get("files", []):
            edited = {
                text
                for _, _, removed, added in hunks(item.get("patch") or "")
                for text in significant(removed, added)
            }
            shared[sha] += len(edited & changed.get(item["filename"], set()))
        subject = commit["commit"]["message"].split("\n")[0]
        merged = re.search(r"\(#(\d+)\)$", subject)
        links[sha] = (
            f"https://github.com/{repo}/pull/{merged.group(1)}"
            if merged
            else commit["html_url"]
        )
    top = [(sha, n) for sha, n in shared.most_common(MAX_EVIDENCE) if n > 0]
    evidence = [links[sha] for sha, _ in top]
    lines_total = sum(len(v) for v in changed.values())
    overlap = f"shares {top[0][1]} of {lines_total} changed lines" if top else ""

    if exact and total and present == total:
        return "landed", evidence, f"all {total} hunks are in {pr['base']['ref']}"
    if present:
        return "partial", evidence, f"{present} of {total} hunks are in {pr['base']['ref']}"
    if top:
        return "candidate", evidence, overlap
    if later:
        evidence = [links[sha] for sha in shas[:MAX_EVIDENCE]]
        return "touched", evidence, f"{len(later)} later commits on the same files"
    return "none", [], ""


def row(url):
    try:
        verdict, evidence, note = check(url)
    except Unchecked as err:
        verdict, evidence, note = "unchecked", [], str(err)
    return "\t".join([url, verdict, " ".join(evidence) or "-", note or "-"])


def main():
    urls = [line.strip() for line in sys.stdin if line.strip()]
    with ThreadPoolExecutor(max_workers=10) as pool:
        for line in pool.map(row, urls):
            print(line, flush=True)


if __name__ == "__main__":
    main()
