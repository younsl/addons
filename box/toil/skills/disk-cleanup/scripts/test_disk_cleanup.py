import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("disk-cleanup.sh")
CARGO_TAG = (
    "Signature: 8a477f597d28d172789f06886806bc55\n"
    "# This file is a cache directory tag created by cargo.\n"
)
OTHER_TAG = "Signature: 8a477f597d28d172789f06886806bc55\n"
OLD = time.time() - 24 * 3600


class TempTargets(unittest.TestCase):
    def setUp(self):
        holder = tempfile.TemporaryDirectory()
        self.addCleanup(holder.cleanup)
        self.root = Path(holder.name).resolve()

    def target(self, name, tag=CARGO_TAG):
        path = self.root / name
        (path / "debug" / "deps").mkdir(parents=True)
        (path / "debug" / "deps" / "lib.rlib").write_text("x")
        if tag:
            (path / "CACHEDIR.TAG").write_text(tag)
        return path

    def age(self):
        for base, _, files in os.walk(self.root, topdown=False):
            for entry in files:
                os.utime(os.path.join(base, entry), (OLD, OLD))
            os.utime(base, (OLD, OLD))

    def clean(self, dry_run=False):
        run = subprocess.run(
            [
                "bash",
                "-c",
                'root=$2 dry=$3 script=$1; set --; source "$script"; '
                'DRY_RUN=$dry; clean_temp_targets "$root" "$root"',
                "test",
                str(SCRIPT),
                str(self.root),
                str(int(dry_run)),
            ],
            capture_output=True,
            text=True,
            check=True,
        )
        return [line.split("\t") for line in run.stdout.splitlines()]

    def test_removes_idle_targets_under_any_name_and_keeps_the_rest(self):
        targets = [self.target("s/emu-target"), self.target("s/cov/llvm-cov-target")]
        notes = self.root / "s" / "notes.sh"
        notes.write_text("echo hi")
        self.age()
        rows = self.clean()
        self.assertEqual([row[0] for row in rows], ["removed", "removed"])
        self.assertFalse(any(path.exists() for path in targets))
        self.assertTrue(notes.exists())

    def test_ignores_dirs_that_cargo_did_not_tag(self):
        kept = [self.target("target", tag=None), self.target("cache", tag=OTHER_TAG)]
        self.age()
        self.assertEqual(self.clean(), [])
        self.assertTrue(all(path.exists() for path in kept))

    def test_skips_a_recent_build(self):
        path = self.target("fresh")
        self.age()
        os.utime(path / "debug" / "deps")
        rows = self.clean()
        self.assertEqual(rows[0][0], "skipped")
        self.assertIn("changed in the last 12 hours", rows[0][3])
        self.assertTrue(path.exists())

    def test_skips_a_dir_in_use(self):
        by_cwd, by_argument = self.target("a+b (1)"), self.target("named")
        self.age()
        users = [
            subprocess.Popen(["/bin/cat"], cwd=by_cwd, stdin=subprocess.PIPE),
            subprocess.Popen(
                ["/bin/sh", "-c", "read _", f"--out-dir={by_argument}/debug"],
                stdin=subprocess.PIPE,
            ),
        ]
        try:
            rows = self.clean()
        finally:
            for user in users:
                user.communicate()
        self.assertEqual([row[0] for row in rows], ["skipped", "skipped"])
        self.assertIn("in use: cat", rows[0][3])
        self.assertTrue(by_cwd.exists() and by_argument.exists())

    def test_reports_a_nested_target_once(self):
        self.target("t")
        self.target("t/llvm-cov-target")
        self.target("t-musl")
        self.age()
        rows = self.clean(dry_run=True)
        self.assertEqual(
            [(row[0], Path(row[2]).name) for row in rows],
            [("would-remove", "t-musl"), ("would-remove", "t")],
        )
        self.assertTrue((self.root / "t" / "CACHEDIR.TAG").exists())


if __name__ == "__main__":
    unittest.main()
