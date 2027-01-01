#!/usr/bin/env python3
"""Usage: python3 scripts/test_render_draft.py"""
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("render_draft.py")
COLUMNS = "| where | figure | meaning | state | as of | source |\n|---|---|---|---|---|---|\n"
SELF = """# Alex | Platform, engineer | self
## 1. Faster order search | done
Status
- Finished on September 30, 2025.

Order search 85% faster
- [Situation] One search took 2 seconds on average at peak hours.
- [Behavior] I rewrote the 30 slowest queries in 2 weeks.
- [Impact] The average fell from 2 seconds to **0.3 seconds**.

Support routing saves about 300 hours a year (estimate)
- [Situation] Sorting one request took 6 minutes.
- [Behavior] I built a tool that sorted 1,200 requests.
- [Impact] One request now takes 1 minute, an estimated 300 hours a year.

My part
- I did the design and the rollout.
role: led | search dashboard

## 2. Server move | in progress
Status
- The move is in progress.

12 of 20 servers moved
- [Situation] Support for 20 servers ends in March.
- [Behavior] I automated the move.
- [Impact] 12 servers moved with 0 outages, and the remaining 8 are in progress.

My part
- I wrote the automation.

To improve
- Check list: one step was missing at first, and a script now checks it.
role: shared | move checklist

## Summary
Results
- Speed: order search is 85% faster.

evidence: dashboards
"""
SELF_LEDGER = COLUMNS + """| 1 | 85%, 2 seconds, 0.3 seconds | average search time | done | 2025-10-15 | dashboard |
| 1 | 30, 2 weeks, 6 minutes, 1 minute, 1,200 | scope and time | done | 2025-09-30 | query list |
| 1 | 300 hours | yearly time saved | estimate | 2025-12-31 | calculation |
| 2 | 12 of 20, 0 | moved servers, outages | done | 2025-12-31 | checklist |
| 2 | 8 | servers still moving | in progress | 2025-12-31 | checklist |
"""
GOALS = "## 1\nObjective: search answers 85% faster.\n## 2\nObjective: move 20 servers.\n"
PEER = """# 김하나 | 주문팀, 엔지니어 | 동료
## 고객 중심
주문 알림 누락 해소
- 저와 함께 원인을 찾아 발송 순서를 바로잡았습니다.
- 빠지던 알림이 하루 **40건에서 0건**으로 줄었고, 9월 19일(금) 이후 그대로입니다.
협업: 직접 | 2025-09-10 스레드

## 함께 일하기
결제 모듈 통합
- 결제 모듈을 하나로 합치는 설계를 맡고 저와 이관을 시험했습니다.
- 서비스 9개가 같은 모듈을 씁니다.
협업: 직접 | 2025-10-02 검토 기록

근거: 가상 문서
"""
PEER_LEDGER = """| 위치 | 수치 | 뜻 | 상태 | 기준일 | 출처 |
|---|---|---|---|---|---|
| 김하나 | 40건, 0건 | 빠진 알림 | 완료 | 2025-09-30 | 지표 |
| 김하나 | 9개 | 모듈을 쓰는 서비스 | 완료 | 2025-10-31 | 목록 |
"""
KOREAN = {
    "lang": "ko",
    "labels": {"self": "본인", "overall": "종합", "role": "기여", "joint": "협업", "evidence": "근거", "missing": "근거 필요"},
    "peer": {
        "forms": {"동료": ["고객 중심", "함께 일하기"]},
        "verdicts": ["직접", "공동", "없음", "없음(유지)"],
        "none": "없음",
        "min_chars": 100,
    },
    "ledger": {
        "columns": ["위치", "수치", "뜻", "상태", "기준일", "출처"],
        "states": {"완료": None, "추정": ["추정|환산", "warn"]},
        "done": ["완료"],
    },
    "units": ["건", "개"],
    "wording": {"weekday": True, "warnings": [["항상|꼼꼼", "trait"]]},
}


def run(draft, ledger, *flags, config=None, goals=None):
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        (tmp / "draft.md").write_text(draft, encoding="utf-8")
        command = [sys.executable, str(SCRIPT), str(tmp / "draft.md"), str(tmp / "out.html"), "--year", "2025", "--paste-dir", str(tmp / "paste")]
        for name, body, flag in (("ledger.md", ledger, "--figures"), ("goals.md", goals, "--goals")):
            if body:
                (tmp / name).write_text(body, encoding="utf-8")
                command += [flag, str(tmp / name)]
        if config is not None:
            (tmp / "config.json").write_text(json.dumps(config, ensure_ascii=False), encoding="utf-8")
        env = {**os.environ, "PERFORMANCE_REVIEW_HOME": str(tmp)}
        result = subprocess.run([*command, *flags], capture_output=True, text=True, env=env)
        page = (tmp / "out.html").read_text(encoding="utf-8") if (tmp / "out.html").exists() else ""
        paste = {p.name: p.read_text(encoding="utf-8") for p in (tmp / "paste").glob("*")}
        return result.returncode, result.stdout + result.stderr, page, paste


class RenderDraft(unittest.TestCase):
    def edit(self, text, old, new):
        self.assertIn(old, text)
        return text.replace(old, new, 1)

    def accepts(self, draft, ledger, *flags, **options):
        code, out, page, paste = run(draft, ledger, *flags, **options)
        self.assertEqual(code, 0, out)
        return out, page, paste

    def rejects(self, message, draft, ledger, *flags, **options):
        code, out, page, paste = run(draft, ledger, *flags, **options)
        self.assertEqual(code, 1, out)
        self.assertIn(message, out)
        self.assertEqual((page, paste), ("", {}))

    def rejects_self(self, message, old, new):
        self.rejects(message, self.edit(SELF, old, new), SELF_LEDGER, "--final")

    def test_self_review(self):
        out, page, paste = self.accepts(SELF, SELF_LEDGER, "--final", "--period", "2025-07-01..2025-12-31", goals=GOALS)
        self.assertNotIn("WARN", out)
        self.assertEqual({name.split(".")[0] for name in paste}, {"c1", "c2", "g1", "g2", "sum"})
        self.assertIn("<strong>0.3 seconds</strong>", paste["c1.html"])
        self.assertIn("<strong>Speed:</strong>", paste["sum.html"])
        self.assertNotIn("**", paste["c1.txt"])
        self.assertNotIn("search dashboard", "".join(paste.values()))
        self.assertIn("search dashboard", page)

    def test_configured_peer_form(self):
        out, page, paste = self.accepts(PEER, PEER_LEDGER, "--final", config=KOREAN)
        self.assertNotIn("WARN", out)
        self.assertIn('<html lang="ko">', page)
        self.assertEqual(len(paste), 4)
        self.assertNotIn("검토 기록", "".join(paste.values()))

    def test_config_rules(self):
        def peer(message, old, new):
            self.rejects(message, self.edit(PEER, old, new), PEER_LEDGER, "--final", config=KOREAN)
        peer("headings or order differ", "## 고객 중심", "## 고객")
        peer("no joint work", "협업: 직접 | 2025-09", "협업: 없음 | 2025-09")
        peer("needs (금)", "19일(금)", "19일(목)")
        peer("41건 has no row", "하루 **40건", "하루 **41건")
        out, *_ = self.accepts(self.edit(PEER, "저와 함께", "항상 저와 함께"), PEER_LEDGER, config=KOREAN)
        self.assertIn("trait", out)

    def test_config_errors(self):
        self.rejects("unknown key peer.form", SELF, SELF_LEDGER, config={"peer": {"form": {}}})
        self.rejects("must name one of their own lists", SELF, SELF_LEDGER, config={"self": {"done": "finished"}})

    def test_figures(self):
        self.rejects_self("31 has no row", "30 slowest", "31 slowest")
        self.rejects_self("0.4seconds has no row", "**0.3 seconds**", "**0.4 seconds**")
        self.rejects_self("30 has no row", "I automated the move", "I automated the move of 30 servers")
        self.rejects("21 has no row", SELF, SELF_LEDGER, goals=self.edit(GOALS, "20 servers", "21 servers"))

    def test_states(self):
        draft = self.edit(SELF, "remaining 8 are in progress", "other 8 are done")
        self.rejects("8 is in progress", draft, SELF_LEDGER)
        draft = SELF.replace(" (estimate)", "").replace("an estimated", "or")
        self.rejects("300hours is estimate", draft, SELF_LEDGER)

    def test_ledger_rows(self):
        for old, new, message in (("| dashboard |", "| |", "source are required"), ("2025-10-15", "October", "YYYY-MM-DD"), ("| estimate |", "| almost |", "state must be")):
            self.rejects(message, SELF, self.edit(SELF_LEDGER, old, new))
        self.rejects("--final needs --figures", SELF, None, "--final")

    def test_period(self):
        out, *_ = self.accepts(SELF, SELF_LEDGER, "--period", "2025-07-01..2025-09-30")
        self.assertIn("outside the period", out)

    def test_shape(self):
        self.rejects_self("once each", "- [Behavior] I automated the move.\n", "")
        self.rejects_self("2 bold figures", "fell from 2 seconds", "fell from **2 seconds**")
        self.rejects_self("needs 'To improve'", "To improve\n", "Other\n")
        self.rejects_self("needs 'role:", "role: led | search dashboard\n", "")

    def test_statement_formats(self):
        star = SELF.replace("[Behavior]", "[Action]").replace("[Impact]", "[Result]")
        config = {"self": {"statement": ["Situation", "Action", "Result"]}}
        self.accepts(star, SELF_LEDGER, config=config)
        self.rejects("[Action]", SELF, SELF_LEDGER, config=config)
        free = self.edit(SELF, "- [Behavior] I automated the move.", "- I automated the move.")
        self.accepts(free, SELF_LEDGER, config={"self": {"statement": []}})

    def test_maximum_length(self):
        self.rejects("above 300", SELF, SELF_LEDGER, config={"self": {"max_chars": 300}})
        self.rejects("above 50", PEER, PEER_LEDGER, config={**KOREAN, "peer": {**KOREAN["peer"], "max_chars": 50}})

    def test_wording(self):
        self.rejects_self("ticket number", "I automated the move", "I automated the move in OPS-123")
        self.rejects_self("activity count", "I automated the move", "I automated the move in 40 commits")

    def test_missing_evidence(self):
        draft = self.edit(SELF, "I automated the move", "I automated the move [evidence needed: date]")
        out, *_ = self.accepts(draft, SELF_LEDGER)
        self.assertIn("evidence needed: date", out)
        self.rejects("evidence needed: date", draft, SELF_LEDGER, "--final")

    def test_missing_evidence_is_not_length(self):
        draft = self.edit(PEER, "설계를 맡고", "설계를 맡고 [근거 필요: " + "가" * 200 + "]")
        config = {**KOREAN, "peer": {**KOREAN["peer"], "min_chars": 250}}
        out, *_ = self.accepts(draft, PEER_LEDGER, config=config)
        self.assertIn("below 250", out)

    def test_template(self):
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, "config.json").write_text(json.dumps(KOREAN, ensure_ascii=False), encoding="utf-8")
            for kind, parts in (("본인", ["| 본인", "기여: led", "## 종합", "| 위치 |"]), ("동료", ["## 고객 중심", "협업: 직접", "추정: 추정|환산"])):
                result = subprocess.run(
                    [sys.executable, str(SCRIPT), "--template", kind],
                    capture_output=True, text=True, env={**os.environ, "PERFORMANCE_REVIEW_HOME": tmp},
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                for part in parts:
                    self.assertIn(part, result.stdout)

    def test_too_few_cases(self):
        config = {**KOREAN, "peer": {**KOREAN["peer"], "multi": 1}}
        out, *_ = self.accepts(PEER, PEER_LEDGER, config=config)
        self.assertIn("needs 1", out)
        self.rejects("needs 1", PEER, PEER_LEDGER, "--final", config=config)
        self.accepts(PEER, PEER_LEDGER, "--final", "--multi", "0", config=config)


if __name__ == "__main__":
    unittest.main()
