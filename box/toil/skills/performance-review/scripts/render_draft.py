#!/usr/bin/env python3
"""Validate a performance review draft (markdown) and render the review HTML.

Usage: render_draft.py DRAFT.md OUT.html --year 2030 [--title "..."] [--final]
       [--figures LEDGER.md] [--period 2030-07-01..2030-12-31] [--goals GOALS.md]
       [--min N] [--multi N] [--paste-dir DIR] [--config FILE]
       render_draft.py --template self|peer
       render_draft.py --show-config
Exits 1 without writing the HTML when a rule is broken.
"""
import argparse
import copy
import datetime
import html
import itertools
import json
import os
import pathlib
import re
import sys
from types import SimpleNamespace

CONFIG_DIR = pathlib.Path(os.environ.get("PERFORMANCE_REVIEW_HOME", "~/.config/performance-review")).expanduser()
DEFAULTS = {
    "lang": "en",
    "reviews_dir": "~/performance-reviews",
    "labels": {
        "self": "self",
        "overall": "Summary",
        "role": "role",
        "joint": "together",
        "evidence": "evidence",
        "missing": "evidence needed",
    },
    "self": {
        "statuses": ["not started", "in progress", "done"],
        "done": "done",
        "topics": ["Status", "My part"],
        "plan": "To improve",
        "roles": ["led", "shared", "supported"],
        "statement": ["Situation", "Behavior", "Impact"],
        "min_chars": 0,
        "max_chars": 0,
        "max_sentence": 180,
    },
    "peer": {
        "forms": {"peer": []},
        "score": "",
        "min_chars": 0,
        "max_chars": 0,
        "multi": 0,
        "multi_from": [],
        "verdicts": ["direct", "shared", "none", "none (kept)"],
        "none": "none",
    },
    "ledger": {
        "columns": ["where", "figure", "meaning", "state", "as of", "source"],
        "states": {
            "done": None,
            "label": None,
            "in progress": ["in progress|ongoing|remaining|so far|under way", "error"],
            "planned": ["planned|plan to|will |next half", "error"],
            "estimate": ["estimat|projected", "error"],
        },
        "done": ["done", "label"],
    },
    "units": "% ms seconds second minutes minute hours hour days day weeks week months month years year GB MB TB".split(),
    "wording": {
        "weekday": False,
        "errors": [
            [r"(?<![A-Za-z])[A-Z]{2,}-\d+", "ticket number"],
            [r"(?i)\b\d[\d,]* (?:commits|pull requests|PRs|tickets)\b", "activity count"],
        ],
        "warnings": [
            [r"(?i)\b(?:always|never|hard[- ]working|team player)\b", "trait or absolute, name the act instead"],
            [r"(?i)\bbetter than (?:the|any|other)\b", "comparison with colleagues"],
        ],
    },
    "ui": {
        "title": "Performance review draft",
        "copy": "Copy",
        "copied": "Copied with formatting",
        "failed": "Copy failed",
        "goals": "Goals",
        "detail": "Goal detail",
        "people": "People",
        "not_entered": "not entered",
        "chars": "{n:,} characters",
        "person": "{team}, {kind}, {questions} questions, {total:,} characters",
    },
}
REPLACED_WHOLE = {("peer", "forms"), ("ledger", "states")}
MONTH = r"(?:Jan|Feb|Mar|Apr|May|June?|July?|Aug|Sep|Oct|Nov|Dec)[a-z]*\.?"
DATES = (
    r"\d{4}-\d\d-\d\d|\d{4}년|\d{1,2}월(?: \d{1,2}일)?(?:\(.\))?|\d{1,2}일\(.\)"
    rf"|\b{MONTH} \d{{1,2}}(?:, \d{{4}})?\b(?!%)|\b{MONTH} \d{{4}}\b|\b(?:in|of|since|by|until) (?:19|20)\d\d\b"
)
VERSIONS = r"[A-Za-z][A-Za-z.]*\d[\d.]*|[A-Z][A-Za-z.]* \d+(?:\.\d+)+|[A-Za-z][A-Za-z.]* \d+(?:\.\d+){2,}"
NOT_FIGURE = re.compile(rf"{DATES}|\d(?:분기|차)|{VERSIONS}|\((?:KR|Input) \d\)")
NOT_METRIC = re.compile(
    rf"{DATES}|{VERSIONS}|[A-Z][A-Za-z.]* \d+(?=[은는이을를로과와의에]|가(?!지)|으로|\s|$)"
)
LABEL = re.compile(r"[^:.\[\]]{1,30}:(?= )")
S = SimpleNamespace()


def merged(base, extra, path=()):
    unknown = set(extra) - set(base)
    if unknown:
        sys.exit(f"config: unknown key {'.'.join((*path, sorted(unknown)[0]))}")
    for key, value in extra.items():
        here = (*path, key)
        if isinstance(base[key], dict) and here not in REPLACED_WHOLE:
            if not isinstance(value, dict):
                sys.exit(f"config: {'.'.join(here)} must be an object")
            merged(base[key], value, here)
        else:
            base[key] = value
    return base


def load_config(path):
    chosen = pathlib.Path(path).expanduser() if path else CONFIG_DIR / "config.json"
    config = copy.deepcopy(DEFAULTS)
    if path or chosen.exists():
        try:
            merged(config, json.loads(chosen.read_text(encoding="utf-8")))
        except (OSError, ValueError) as error:
            sys.exit(f"config: {chosen}: {error}")
    return config, chosen


def configure(config):
    S.__dict__.update(config["labels"], ui=config["ui"], lang=config["lang"], me=SimpleNamespace(**config["self"]))
    S.peer = SimpleNamespace(**config["peer"])
    S.columns, S.states, S.done_states = config["ledger"]["columns"], config["ledger"]["states"], config["ledger"]["done"]
    S.errors, S.warnings = config["wording"]["errors"], config["wording"]["warnings"]
    S.weekday = config["wording"]["weekday"]
    S.missing_mark = re.compile(rf"\[{re.escape(S.missing)}[^\]]*\]")
    units = "|".join(re.escape(u) for u in sorted(config["units"], key=len, reverse=True))
    S.figure = re.compile(rf"\d[\d,]*(?:\.\d+)?(?:억(?: ?\d[\d,]*만)?|만|천)?(?: ?(?:{units}))?")
    if len(S.columns) != 6:
        sys.exit("config: ledger.columns needs six names: where, figure, meaning, state, as of, source")
    unknown = set(S.done_states) - set(S.states)
    if unknown or S.me.done not in S.me.statuses or S.peer.none not in S.peer.verdicts:
        sys.exit("config: ledger.done, self.done and peer.none must name one of their own lists")


def parse(src):
    preface, people, person, answer, topic = [], [], None, None, None
    for no, raw in enumerate(src.splitlines(), 1):
        s = raw.strip()
        if not s:
            continue
        if s.startswith("# "):
            f = [x.strip() for x in s[2:].split("|")]
            if len(f) != 3 or f[2] not in (*S.peer.forms, S.self):
                sys.exit(f"line {no}: expected '# Name | team, role | {' or '.join([*S.peer.forms, S.self])}'")
            person = {"name": f[0], "team": f[1], "kind": f[2], "answers": [], "evidence": ""}
            people.append(person)
            answer = topic = None
        elif person is None:
            preface.append(s)
        elif s.startswith("## "):
            q, status = s[3:].strip(), None
            if person["kind"] == S.self and q != S.overall:
                q, _, status = (x.strip() for x in q.rpartition("|"))
            answer = {"q": q, "status": status, "topics": [], "roles": []}
            person["answers"].append(answer)
            topic = None
        elif s.startswith(f"{S.role}:") and person["kind"] == S.self:
            if topic is None:
                sys.exit(f"line {no}: {S.role} line before any title")
            role, _, why = s[len(S.role) + 1:].partition("|")
            answer["roles"].append((role.strip(), why.strip()))
        elif s.startswith(f"{S.joint}:"):
            if topic is None or topic["collab"]:
                sys.exit(f"line {no}: {S.joint} line must follow one title, once")
            verdict, _, why = s[len(S.joint) + 1:].partition("|")
            topic["collab"] = (verdict.strip(), why.strip())
        elif s.startswith(f"{S.evidence}:"):
            person["evidence"] = s[len(S.evidence) + 1:].strip()
        elif answer is None:
            sys.exit(f"line {no}: text before the first '## ' heading")
        elif s.startswith("- "):
            if topic is None:
                sys.exit(f"line {no}: bullet without a title line above it")
            topic["points"].append(s[2:].strip())
        else:
            topic = {"title": s, "points": [], "collab": None}
            answer["topics"].append(topic)
    return preface, people


def plain(s):
    return s.replace("**", "")


def text(answer):
    return "\n\n".join("\n".join([t["title"]] + [f"- {plain(p)}" for p in t["points"]]) for t in answer["topics"])


def size(answer):
    return len(S.missing_mark.sub("", text(answer)))


def has_metric(topic):
    return any(S.missing_mark.search(x) for x in topic["points"]) or any(re.search(r"\d", NOT_METRIC.sub("", x)) for x in topic["points"])


def check_bold(answer, errors):
    for t in answer["topics"]:
        label = f"{answer['q']} / {t['title']}"
        if "**" in t["title"]:
            errors.append(f"{label}: titles are bold already, drop the '**'")
        groups = [[p] for p in t["points"]] if answer["q"] == S.overall else [t["points"]]
        for group in groups:
            spans = [x for p in group for x in re.findall(r"\*\*(.+?)\*\*", p)]
            if sum(p.count("**") for p in group) != 2 * len(spans):
                errors.append(f"{label}: unbalanced '**'")
            if len(spans) > 1:
                errors.append(f"{label}: {len(spans)} bold figures, keep the one an executive would remember")
            errors += [f"{label}: bold without a figure: {x!r}" for x in spans if not re.search(r"\d", x)]


def figures(s):
    return [re.sub(r"[ ,]", "", m) for m in S.figure.findall(NOT_FIGURE.sub(" ", plain(s)))]


def read_ledger(path, period, warnings):
    _, name_figure, name_meaning, name_state, name_as_of, name_source = S.columns
    rows, errors = [], []
    for no, raw in enumerate(open(path, encoding="utf-8"), 1):
        if not raw.startswith("|"):
            continue
        cells = [c.strip() for c in raw.strip().strip("|").split("|")]
        if cells == S.columns or all(re.fullmatch(r":?-+:?", c) for c in cells):
            continue
        where = f"{pathlib.Path(path).name} line {no}"
        if len(cells) != len(S.columns):
            errors.append(f"{where}: needs the columns {S.columns}")
            continue
        row = dict(zip(("where", "figure", "meaning", "state", "as_of", "source"), cells))
        try:
            day = datetime.date.fromisoformat(row["as_of"])
            dated = day <= datetime.date.today()
            if period and not period[0] <= day <= period[1]:
                warnings.append(f"{where}: {row['figure']} is from {day}, outside the period")
        except ValueError:
            dated = False
        if not dated:
            errors.append(f"{where}: {name_as_of} must be a past YYYY-MM-DD, got {row['as_of']!r}")
        if row["state"] not in S.states:
            errors.append(f"{where}: {name_state} must be one of {list(S.states)}")
        if not row["meaning"] or not row["source"]:
            errors.append(f"{where}: {name_meaning} and {name_source} are required")
        if not figures(row["figure"]):
            errors.append(f"{where}: no {name_figure} in {row['figure']!r}")
        row["scopes"] = {x.strip() for x in row["where"].split(",")}
        row["tokens"] = set(figures(row["figure"]))
        rows.append(row)
    return rows, errors


def check_figures(people, goals, rows, errors, warnings):
    lines = []
    for p in people:
        for n, a in enumerate(p["answers"], 1):
            scope = p["name"] if p["kind"] != S.self else S.overall if a["q"] == S.overall else str(n)
            for t in a["topics"]:
                context = " ".join([t["title"], *t["points"]])
                lines += [(scope, f"{scope} / {t['title']}", x, x if scope == S.overall else context) for x in (t["title"], *t["points"])]
    lines += [(str(n), f"{n} / {S.ui['detail']}", x, None) for n, body in goals.items() for x in body.splitlines()]
    used = set()
    for scope, where, line, context in lines:
        for token in figures(line):
            hits = [i for i, r in enumerate(rows) if token in r["tokens"] and (scope == S.overall or scope in r["scopes"])]
            used.update(hits)
            if not hits:
                errors.append(f"{where}: {token} has no row in the figure ledger")
                continue
            states = {rows[i]["state"] for i in hits if rows[i]["state"] in S.states}
            if context is None or states & set(S.done_states):
                continue
            for state in states:
                pattern, level = S.states[state]
                if not re.search(pattern, context, re.I):
                    (errors if level == "error" else warnings).append(f"{where}: {token} is {state} in the ledger, the sentence does not say so")
    return len(rows) - len(used)


def wording(where, s, year, rule_sets):
    for rules, out in rule_sets:
        for pattern, why in rules:
            for m in re.finditer(pattern, s):
                out.append(f"{where}: {why}: ...{s[max(0, m.start()-15):m.end()+10]!r}")
    if not S.weekday:
        return
    for m in re.finditer(r"(?:(\d{4})년 )?(\d{1,2})월 (\d{1,2})일(?:\((.)\))?", s):
        want = "월화수목금토일"[datetime.date(int(m[1] or year), int(m[2]), int(m[3])).weekday()]
        if m[4] != want:
            rule_sets[0][1].append(f"{where}: {m[0]} needs ({want})")


def check_length(answer, where, limit, errors):
    if limit and len(text(answer)) > limit:
        errors.append(f"{where}: {len(text(answer))} chars, above {limit}")


def check_statement(topic, label, errors, warnings):
    names = S.me.statement
    found = [re.match(r"\[([^\]]+)\] ", x) for x in topic["points"]]
    if names and [m and m[1] for m in found] != names:
        errors.append(f"{label}: needs {', '.join(f'[{x}]' for x in names)} once each, in this order")
    for m, x in zip(found, topic["points"]):
        size = len(plain(x[m.end():] if m else x))
        if size > S.me.max_sentence:
            warnings.append(f"{label}: {size} chars in {m[0].strip() if m else 'a bullet'}, aim for {S.me.max_sentence}")


def check_self(p, year, errors, warnings):
    goals = [a for a in p["answers"] if a["q"] != S.overall]
    if not goals or p["answers"][-1]["q"] != S.overall or len(goals) != len(p["answers"]) - 1:
        errors.append(f"{p['name']}: needs goals first and one '## {S.overall}' last")
    if not p["evidence"]:
        errors.append(f"{p['name']}: no {S.evidence} line")
    for a in p["answers"]:
        where, titles = a["q"], [t["title"] for t in a["topics"]]
        check_length(a, where, S.me.max_chars, errors)
        wording(where, text(a), year, [(S.errors, errors)])
        check_bold(a, errors)
        for t in a["topics"]:
            if not t["points"]:
                errors.append(f"{where} / {t['title']}: no points")
        if a["q"] == S.overall:
            if not a["topics"]:
                errors.append(f"{where}: no titles")
            continue
        if a["status"] not in S.me.statuses:
            errors.append(f"{where}: status must be one of {S.me.statuses}")
        errors += [f"{where}: no '{x}'" for x in S.me.topics if x not in titles]
        if a["status"] != S.me.done and S.me.plan not in titles:
            errors.append(f"{where}: not {S.me.done}, needs '{S.me.plan}'")
        if len(text(a)) < S.me.min_chars:
            errors.append(f"{where}: {len(text(a))} chars, below {S.me.min_chars}")
        results = [t for t in a["topics"] if t["title"] not in (*S.me.topics, S.me.plan)]
        if not a["roles"] or any(role not in S.me.roles or not why for role, why in a["roles"]):
            errors.append(f"{where}: needs '{S.role}: {'/'.join(S.me.roles)} | {S.evidence}'")
        if not results:
            errors.append(f"{where}: no result")
        for t in results:
            label = f"{where} / {t['title']}"
            check_statement(t, label, errors, warnings)
            if not has_metric(t):
                errors.append(f"{label}: no metric in the bullets (title, dates and versions do not count)")


def check(people, year, minimum, final, min_multi):
    errors, warnings = [], []
    for p in people:
        for a in p["answers"]:
            for m in S.missing_mark.findall(text(a)):
                (errors if final else warnings).append(f"{p['name']} / {a['q']}: {m}")
    if any(p["kind"] == S.self for p in people) and len(people) > 1:
        errors.append("a self-review draft holds only one person")
    for p in people:
        n = p["name"]
        if p["kind"] == S.self:
            check_self(p, year, errors, warnings)
            continue
        form = S.peer.forms[p["kind"]]
        if form and [a["q"] for a in p["answers"]] != form:
            errors.append(f"{n}: headings or order differ from the {p['kind']} form")
        if not p["evidence"]:
            errors.append(f"{n}: no {S.evidence} line")
        total = sum(size(a) for a in p["answers"])
        if total < minimum:
            (errors if final else warnings).append(f"{n}: {total} chars, below {minimum}")
        multi = [a["q"] for a in p["answers"] if a["q"] in (S.peer.multi_from or form or [a["q"]]) and len(a["topics"]) >= 2]
        if len(multi) < min_multi:
            (errors if final else warnings).append(f"{n}: only {len(multi)} questions have 2+ titles, needs {min_multi} {multi}")
        for a in p["answers"]:
            where = f"{n} / {a['q']}"
            check_length(a, where, S.peer.max_chars, errors)
            if not a["topics"]:
                errors.append(f"{where}: no titles")
            for t in a["topics"]:
                if len(t["points"]) < 2:
                    errors.append(f"{where} / {t['title']}: fewer than 2 points")
                if not has_metric(t):
                    errors.append(f"{where} / {t['title']}: no metric in the bullets (title, dates and versions do not count)")
                label = f"{where} / {t['title']}"
                verdict, why = t["collab"] or ("", "")
                if verdict not in S.peer.verdicts or not why:
                    errors.append(f"{label}: needs '{S.joint}: {'/'.join(S.peer.verdicts)} | {S.evidence}'")
                elif verdict == S.peer.none:
                    (errors if final else warnings).append(f"{label}: no joint work on record")
            wording(where, text(a), year, [(S.errors, errors), (S.warnings, warnings)])
            check_bold(a, errors)
    return errors, warnings


CSS = """:root{--bg:#fff;--fg:#111;--mut:#666;--line:#ddd;--soft:#f5f5f5}
@media(prefers-color-scheme:dark){:root{--bg:#111;--fg:#eee;--mut:#999;--line:#333;--soft:#1c1c1c}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--fg);font:16px/1.7 -apple-system,"Apple SD Gothic Neo","Noto Sans KR",sans-serif;word-break:keep-all}
main{max-width:860px;margin:0 auto;padding:48px 20px 96px}h1{font-size:30px;margin:0 0 8px}h2{font-size:22px;margin:48px 0 12px}h3{font-size:17px;margin:28px 0 8px}
.mut{color:var(--mut);font-size:14px}nav{display:flex;flex-wrap:wrap;gap:8px}nav a{border:1px solid var(--line);border-radius:6px;padding:4px 12px;color:inherit;text-decoration:none}
.p{border:1px solid var(--line);border-radius:10px;padding:24px;margin:24px 0;scroll-margin-top:16px}.p h2{margin:0}
.q{border-top:1px solid var(--line);padding:16px 0;margin-top:8px}.h{display:flex;align-items:center;gap:10px;flex-wrap:wrap}.h b{flex:1}
.s{background:var(--fg);color:var(--bg);border-radius:4px;padding:1px 8px;font-size:13px}button{font:inherit;font-size:13px;border:1px solid var(--line);background:var(--bg);color:inherit;border-radius:6px;padding:2px 10px;cursor:pointer}
.note{border:2px solid #c33;border-radius:8px;padding:12px 20px;margin:20px 0}.note p{margin:6px 0}a{color:inherit}
details{margin:12px 0}summary{cursor:pointer}details p{margin:4px 0}.t{font-weight:600;margin:14px 0 0}ul{margin:4px 0;padding-left:22px}li{margin:4px 0}.c{font-size:13px;color:var(--mut);margin:2px 0 0;overflow-wrap:anywhere}.c b{border:1px solid var(--line);border-radius:4px;padding:0 6px;margin-right:6px;color:var(--fg)}.c.no b{border-color:#c33;color:#c33}.ev{background:var(--soft);border-radius:8px;padding:12px 16px;font-size:13px;color:var(--mut);overflow-wrap:anywhere}"""
JS = """document.querySelectorAll("button").forEach(b=>b.onclick=ev=>{ev.preventDefault();const put=e=>{e.preventDefault();e.clipboardData.setData("text/html",b.dataset.html);e.clipboardData.setData("text/plain",b.dataset.raw)};document.addEventListener("copy",put);const ok=document.execCommand("copy");document.removeEventListener("copy",put);b.textContent=ok?"@copied":"@failed";setTimeout(()=>b.textContent="@copy",1500)})"""


def bullets(items, fmt=html.escape):
    return "<ul>" + "".join(f"<li>{fmt(i)}</li>" for i in items) + "</ul>"


def labeled(s):
    m = LABEL.match(s)
    return f"<strong>{html.escape(m[0])}</strong>{inline(s[m.end():])}" if m else inline(s)


def rich(answer):
    return "<p><br></p>".join(
        f"<p><strong>{html.escape(t['title'])}</strong></p>{bullets(t['points'], labeled)}" for t in answer["topics"])


def button(plain_text, rich_text):
    return f'<button data-raw="{html.escape(plain_text)}" data-html="{html.escape(rich_text)}">{html.escape(S.ui["copy"])}</button>'


def goal_lines(body):
    label = lambda x: re.sub(r"^([^:]{1,30}:)", r"<strong>\1</strong>", html.escape(x))
    return "".join(f"<p>{label(x) if x.strip() else '<br>'}</p>" for x in body.splitlines())


def read_goals(path, count):
    parts = re.split(r"(?m)^## (\d+)[ \t]*\n", open(path, encoding="utf-8").read())
    goals = {int(n): body.strip() for n, body in zip(parts[1::2], parts[2::2])}
    if sorted(goals) != list(range(1, count + 1)):
        sys.exit(f"{path}: needs '## 1' to '## {count}', found {sorted(goals)}")
    return goals


def write_paste(folder, people, goals):
    folder = pathlib.Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    items = {}
    for i, p in enumerate(people, 1):
        for j, a in enumerate(p["answers"], 1):
            if p["kind"] != S.self:
                name = f"p{i}-{j}"
            else:
                name = "sum" if a["q"] == S.overall else f"c{j}"
            items[name] = (text(a), rich(a))
    items.update({f"g{n}": (body, goal_lines(body)) for n, body in goals.items()})
    for name, (plain_text, rich_text) in items.items():
        (folder / f"{name}.txt").write_text(plain_text, encoding="utf-8")
        (folder / f"{name}.html").write_text(rich_text, encoding="utf-8")
    return sorted(items)


def inline(s):
    s = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", html.escape(s))
    return re.sub(r"\[([^\]]+)\]\((https://[^\s)]+)\)", r'<a href="\2">\1</a>', s)


def callout(lines):
    o = ['<div class="note">']
    for is_bullet, group in itertools.groupby(lines, lambda x: x.startswith("- ")):
        o += [bullets([x[2:] for x in group], inline)] if is_bullet else [f"<p>{inline(x)}</p>" for x in group]
    return "".join(o + ["</div>"])


def collab(topic):
    verdict, why = topic["collab"]
    cls = "c no" if verdict.startswith(S.peer.none) else "c"
    return f'<p class="{cls}"><b>{html.escape(S.joint)} {html.escape(verdict)}</b>{html.escape(why)}</p>'


def render_self(p, goals):
    e = html.escape
    o = [f"<h2>{e(S.ui['goals'])}</h2><nav>" + "".join(f'<a href="#g{i}">{e(a["q"])}</a>' for i, a in enumerate(p["answers"])) + "</nav>"]
    for i, a in enumerate(p["answers"]):
        badge = f'<span class="s">{e(a["status"])}</span>' if a["status"] else ""
        o.append(f'<section class="p" id="g{i}"><div class="h"><h2 style="flex:1">{e(a["q"])}</h2>{badge}{button(text(a), rich(a))}</div><div class="mut">{e(S.ui["chars"].format(n=len(text(a))))}</div>')
        if i + 1 in goals:
            body = goals[i + 1]
            o.append(f'<details><summary>{e(S.ui["detail"])} {button(body, goal_lines(body))}</summary>{goal_lines(body)}</details>')
        for t in a["topics"]:
            o.append(f'<p class="t">{e(t["title"])}</p>{bullets(t["points"], labeled)}')
        o += [f'<p class="c" style="margin-top:14px"><b>{e(S.role)} {e(role)}</b>{e(why)}</p>' for role, why in a["roles"]]
        o.append("</section>")
    o.append(f'<div class="ev">{e(S.evidence)}({e(S.ui["not_entered"])}): {e(p["evidence"])}</div>')
    return o


def render(title, preface, people, goals):
    e, o, script = html.escape, [], JS
    for name in ("copied", "failed", "copy"):
        script = script.replace(f'"@{name}"', json.dumps(S.ui[name], ensure_ascii=False))
    o.append(f'<!DOCTYPE html><html lang="{S.lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{e(title)}</title><style>{CSS}</style></head><body><main><h1>{e(title)}</h1>')
    pending, note = [], []
    for s in preface + [""]:
        if s.startswith("> "):
            note.append(s[2:])
            continue
        if note:
            o.append(callout(note))
            note = []
        if s.startswith("- "):
            pending.append(s[2:])
            continue
        if pending:
            o.append(bullets(pending, inline))
            pending = []
        if s.startswith("### "):
            o.append(f"<h3>{e(s[4:])}</h3>")
        elif s:
            o.append(f'<p class="mut">{inline(s)}</p>')
    if people[0]["kind"] == S.self:
        o += render_self(people[0], goals)
        people = []
    else:
        o.append(f"<h2>{e(S.ui['people'])}</h2><nav>" + "".join(f'<a href="#p{i}">{e(p["name"])}</a>' for i, p in enumerate(people)) + "</nav>")
    score = f'<span class="s">{e(S.peer.score)}</span>' if S.peer.score else ""
    for i, p in enumerate(people):
        total = sum(len(text(a)) for a in p["answers"])
        o.append(f'<section class="p" id="p{i}"><h2>{e(p["name"])}</h2><div class="mut">{e(S.ui["person"].format(team=p["team"], kind=p["kind"], questions=len(p["answers"]), fields=len(p["answers"]) * 2, total=total))}</div>')
        for j, a in enumerate(p["answers"], 1):
            o.append(f'<div class="q"><div class="h"><b>{j}. {e(a["q"])}</b>{score}{button(text(a), rich(a))}</div>')
            o += [f'<p class="t">{e(t["title"])}</p>{bullets(t["points"], labeled)}{collab(t)}' for t in a["topics"]]
            o.append("</div>")
        o.append(f'<div class="ev">{e(S.evidence)}({e(S.ui["not_entered"])}): {e(p["evidence"])}</div></section>')
    o.append(f"</main><script>{script}</script></body></html>")
    return "\n".join(o)


def template(kind):
    joint = f"{S.joint}: {S.peer.verdicts[0]} | ..."
    if kind == S.self:
        points = "\n".join(f"- [{x}] ..." for x in S.me.statement) or "- ..."
        topics = [f"{x}\n- ..." for x in S.me.topics]
        body = "\n\n".join([topics[0], f"...\n{points}", *topics[1:], f"{S.me.plan}\n- ..."])
        body = f"## 1. ... | {' / '.join(S.me.statuses)}\n{body}\n{S.role}: {' / '.join(S.me.roles)} | ...\n\n## {S.overall}\n...\n- ..."
    else:
        body = "\n\n".join(f"## {q}\n...\n- ...\n- ...\n{joint}" for q in S.peer.forms[kind] or ["..."])
    row = "| " + " | ".join(S.columns) + " |\n|" + "---|" * len(S.columns)
    words = [f"{name}: {rule[0]}" for name, rule in S.states.items() if rule]
    return f"# ... | ... | {kind}\n{body}\n\n{S.evidence}: ...\n\n{row}\n\n" + "\n".join(words)


def read_period(text):
    start, _, end = text.partition("..")
    return datetime.date.fromisoformat(start), datetime.date.fromisoformat(end)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("src", nargs="?")
    ap.add_argument("out", nargs="?")
    ap.add_argument("--year", type=int, default=datetime.date.today().year, help="year of dates written without one")
    ap.add_argument("--title")
    ap.add_argument("--min", type=int, help="characters per person, instead of peer.min_chars")
    ap.add_argument("--multi", type=int, help="questions that need 2+ titles, instead of peer.multi")
    ap.add_argument("--final", action="store_true", help="before entry: also reject missing evidence and cases without joint work")
    ap.add_argument("--goals", help="self-review only: goal detail file with one '## n' section per goal")
    ap.add_argument("--figures", help="figure ledger, required with --final")
    ap.add_argument("--period", type=read_period, help="START..END, warns about figures measured outside it")
    ap.add_argument("--paste-dir", help="also write one .txt and .html pair per field, for clip.swift")
    ap.add_argument("--config", help="instead of config.json in $PERFORMANCE_REVIEW_HOME or ~/.config/performance-review")
    ap.add_argument("--template", metavar="KIND", help="print an empty draft and ledger in the configured names and stop")
    ap.add_argument("--show-config", action="store_true", help="print the settings in effect and stop")
    a = ap.parse_args()
    config, chosen = load_config(a.config)
    configure(config)
    if a.show_config:
        print(f"{chosen} ({'loaded' if chosen.exists() else 'not found, defaults'})", file=sys.stderr)
        print(json.dumps(config, ensure_ascii=False, indent=2))
        return
    if a.template:
        if a.template not in (S.self, *S.peer.forms):
            sys.exit(f"--template takes one of {[S.self, *S.peer.forms]}")
        print(template(a.template))
        return
    if not a.src or not a.out:
        ap.error("DRAFT.md and OUT.html are required")
    preface, people = parse(open(a.src, encoding="utf-8").read())
    minimum = S.peer.min_chars if a.min is None else a.min
    errors, warnings = check(people, a.year, minimum, a.final, S.peer.multi if a.multi is None else a.multi)
    goals = read_goals(a.goals, len(people[0]["answers"]) - 1) if a.goals and people else {}
    unused = None
    if a.figures:
        rows, bad = read_ledger(a.figures, a.period, warnings)
        errors += bad
        unused = check_figures(people, goals, rows, errors, warnings)
    elif a.final:
        errors.append("--final needs --figures")
    for p in people:
        print(p["name"], p["kind"], sum(len(text(x)) for x in p["answers"]), [len(text(x)) for x in p["answers"]])
    for w in warnings:
        print("WARN ", w)
    for x in errors:
        print("ERROR", x)
    if errors or not people:
        sys.exit(1)
    open(a.out, "w", encoding="utf-8").write(render(a.title or S.ui["title"], preface, people, goals))
    result = {"people": len(people), "out": a.out}
    if unused is not None:
        result["ledger_rows_not_used"] = unused
    if a.paste_dir:
        result["paste"] = write_paste(a.paste_dir, people, goals)
    print(json.dumps(result, ensure_ascii=False))


if __name__ == "__main__":
    main()
