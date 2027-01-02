#!/usr/bin/env python3
"""Measure active work time from Claude Code session logs and convert it to story points.

A session is cut into turns, one per user prompt. Only turns where the prompt or
Claude names the work count, a mention in tool output does not. Pauses longer than --idle minutes are left out, and time shared by
parallel sessions counts once.
"""

import argparse
import re
import sys
from concurrent.futures import ProcessPoolExecutor
from datetime import datetime, timedelta
from pathlib import Path

HOURS_PER_SP = 8
STEPS = [0.062, 0.125, 0.25, 0.5, 1]
TOLERANCE = 0.9


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--match",
        required=True,
        help="regular expression naming the work: component, branch, or issue key",
    )
    parser.add_argument("--since", required=True, help="first work day, YYYY-MM-DD")
    parser.add_argument("--until", help="last work day, YYYY-MM-DD (default: --since)")
    parser.add_argument("--idle", type=float, default=5, help="longest pause in minutes")
    parser.add_argument(
        "--root", type=Path, default=Path.home() / ".claude" / "projects"
    )
    return parser.parse_args()


STAMP = re.compile(rb'"timestamp":"(\d{4}-\d\d-\d\dT[\d:.]+Z)"')
USER = re.compile(rb'"type":"user"')
ASSISTANT = re.compile(rb'"type":"assistant"')
TOOL_RESULT = re.compile(rb'"type":"tool_result"|"isMeta":true')


def is_prompt(line):
    return bool(USER.search(line)) and not TOOL_RESULT.search(line)


def turns(data, pattern):
    """Yield (timestamps, matched) per turn, in file order."""
    stamps, matched = [], False
    for line in data.splitlines():
        found = STAMP.search(line)
        if not found:
            continue
        stamp = datetime.fromisoformat(found[1].decode().replace("Z", "+00:00"))
        prompt = is_prompt(line)
        if prompt:
            if stamps:
                yield stamps, matched
            stamps, matched = stamps[-1:], False
        stamps.append(stamp)
        if not matched and (prompt or ASSISTANT.search(line)):
            matched = bool(pattern.search(line))
    if stamps:
        yield stamps, matched


def scan(job):
    """Return (matching turns, active spans) of one session log."""
    path, pattern, first, last, idle = job
    data = path.read_bytes()
    if not pattern.search(data):
        return 0, []
    count, spans = 0, []
    for stamps, matched in turns(data, pattern):
        if matched and first <= stamps[-1] < last:
            count += 1
            spans += [
                (a, b) for a, b in zip(stamps, stamps[1:]) if timedelta(0) < b - a <= idle
            ]
    return count, spans


def merged(spans):
    result = []
    for start, end in sorted(spans):
        if result and start <= result[-1][1]:
            result[-1][1] = max(result[-1][1], end)
        else:
            result.append([start, end])
    return result


def story_points(hours):
    """Round down to a step, which counts as reached at 90 percent of its hours."""
    points = hours / HOURS_PER_SP / TOLERANCE
    if points >= 2:
        return int(points)
    return max([step for step in STEPS if step <= points], default=STEPS[0])


def main():
    args = parse_args()
    pattern = re.compile(args.match.encode(), re.IGNORECASE)
    first = datetime.fromisoformat(args.since).astimezone()
    last = datetime.fromisoformat(args.until or args.since).astimezone() + timedelta(days=1)
    idle = timedelta(minutes=args.idle)

    jobs = [
        (path, pattern, first, last, idle)
        for path in args.root.glob("*/*.jsonl")
        if path.stat().st_mtime >= first.timestamp()
    ]
    with ProcessPoolExecutor(max_workers=4) as pool:
        results = [result for result in pool.map(scan, jobs) if result[0]]
    spans = [span for _, found in results for span in found]
    if not spans:
        sys.exit("no matching session, ask for the hours")

    blocks = merged(spans)
    hours = sum((end - start).total_seconds() for start, end in blocks) / 3600
    start, end = blocks[0][0].astimezone(), blocks[-1][1].astimezone()
    print(f"hours={hours:.1f} sp={story_points(hours):g}")
    print(f"turns={sum(n for n, _ in results)} sessions={len(results)} from={start:%F} to={end:%F}")


if __name__ == "__main__":
    main()
