# How jira-issue works

The [jira-issue skill](../skills/jira-issue/SKILL.md) records finished or planned work as a Jira issue. This page sums up how it does that for anyone who uses it.

## Flow

<a href="assets/jira-issue-flow.svg"><img src="assets/jira-issue-flow.png" alt="Every issue gets a measured SP and an epic that fits its date" width="760"></a>

Ask in plain words, such as "create an issue for this work". The report lists the key, link, hours, story points (SP), epic, and status.

## Story points

<a href="assets/jira-issue-story-points.svg"><img src="assets/jira-issue-story-points.png" alt="SP comes from active time, not from the size of the change" width="760"></a>

- [worktime.py](../skills/jira-issue/scripts/worktime.py) reads the Claude Code session logs on your machine and prints only totals.
- An SP or hours you name always win. Mention meetings and console work, since the logs do not hold them.

## Epic

<a href="assets/jira-issue-epic.svg"><img src="assets/jira-issue-epic.png" alt="The period rules an epic out before its topic is judged" width="760"></a>

- Work recorded later uses the day it was done, not today.
- An issue that already has the wrong epic is reported with a replacement and changed only when you agree.
