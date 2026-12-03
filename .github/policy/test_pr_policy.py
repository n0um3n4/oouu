"""Exercise policy cases with synthetic pull requests and disposable Git history."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from pr_policy import valid_subject


POLICY = Path(__file__).with_name("pr_policy.py").resolve()


class SubjectTests(unittest.TestCase):
    def test_subject_format_and_boundaries(self):
        cases = {
            "fix: preserve empty fields": True,
            "feat(csv/v2)!: update schema": True,
            "fix: " + "x" * 67: True,
            "fix: " + "x" * 68: False,
            "feature: add parser": False,
            "fix(CSV): update parser": False,
            "fix: ": False,
            "fix:  update parser": False,
            "fix: update parser ": False,
            "fix: update\nparser": False,
            "fixup! fix: update parser": False,
        }
        for subject, expected in cases.items():
            with self.subTest(subject=subject):
                self.assertEqual(valid_subject(subject), expected)


class PullRequestTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.repo = Path(directory.name)
        self.git("init", "-b", "main", "-q")
        self.git("config", "user.name", "Policy Tests")
        self.git("config", "user.email", "policy@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.git("commit", "--allow-empty", "-qm", "Initial commit")
        self.base = self.git("rev-parse", "HEAD")
        self.git("switch", "-qc", "feature")

    def git(self, *args: str) -> str:
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True).strip()

    def commit(self, name: str, contents: bytes, subject: str = "fix: update fixture"):
        (self.repo / name).write_bytes(contents)
        self.git("add", "--", name)
        self.git("commit", "-qm", subject)

    def check(self, title: str = "fix: update fixtures", base: str | None = None):
        event = self.repo / ".git" / "test-event.json"
        event.write_text(
            json.dumps({"pull_request": {
                "title": title,
                "base": {"sha": self.base if base is None else base},
                "head": {"sha": self.git("rev-parse", "HEAD")},
            }}),
            encoding="utf-8",
        )
        return subprocess.run(
            [sys.executable, str(POLICY), str(event)],
            cwd=self.repo, text=True, capture_output=True, check=False,
        )

    def test_limits_are_inclusive_and_main_only_changes_are_ignored(self):
        for index in range(8):
            self.commit(f"fixture {index}", b"one\n" * 50)
        self.git("switch", "-q", "main")
        self.commit("base-only", b"base\n" * 401)
        updated_base = self.git("rev-parse", "HEAD")
        self.git("switch", "-q", "feature")
        result = self.check(base=updated_base)
        self.assertEqual(result.returncode, 0, result.stderr)

        self.commit("ninth", b"one\n")
        result = self.check(base=updated_base)
        self.assertEqual(result.returncode, 1)
        self.assertIn("9 commits", result.stderr)
        self.assertIn("PR changes 401 text lines", result.stderr)

    def test_each_commit_counts_additions_and_deletions(self):
        self.commit("fixture", b"before\n" * 200)
        self.commit("fixture", b"after\n" * 201)
        result = self.check()
        self.assertEqual(result.returncode, 1)
        self.assertIn("changes 401 text lines", result.stderr)
        self.assertNotIn("PR changes", result.stderr)

    def test_rejects_bad_commit_subject_and_edited_title(self):
        self.commit("fixture", b"one\n", "update fixture")
        result = self.check("fix:  malformed title")
        self.assertEqual(result.returncode, 1)
        self.assertIn("PR title", result.stderr)
        self.assertIn("needs a Conventional Commits subject", result.stderr)

    def test_rejects_merge_commits(self):
        self.commit("fixture", b"one\n")
        self.git("switch", "-q", "main")
        self.commit("base-only", b"two\n")
        updated_base = self.git("rev-parse", "HEAD")
        self.git("switch", "-q", "feature")
        self.git("merge", "--no-ff", "-qm", "chore: merge main", "main")
        result = self.check(base=updated_base)
        self.assertEqual(result.returncode, 1)
        self.assertIn("must have one parent", result.stderr)

    def test_binary_diff_and_tab_in_path(self):
        self.commit("binary", b"\0\x01")
        self.commit("with\ttab", b"one\n")
        result = self.check()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_rejects_invalid_base_and_git_failure(self):
        for base, message in (("--all", "expected full Git commit IDs"),
                              ("0" * 40, "Could not check the pull request")):
            with self.subTest(base=base):
                result = self.check(base=base)
                self.assertEqual(result.returncode, 1)
                self.assertIn(message, result.stderr)

    def test_rejects_nonstring_title(self):
        result = self.check(420)
        self.assertEqual(result.returncode, 1)
        self.assertIn("expected a pull request title", result.stderr)
