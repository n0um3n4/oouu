"""Check the review policy for the base and head of a GitHub pull request."""

import argparse
from dataclasses import dataclass
import json
from pathlib import Path
import re
import subprocess
import sys


MAX_LINES = 400
MAX_COMMITS = 8
SUBJECT = re.compile(
    r"(?:feat|fix|docs|refactor|perf|test|build|ci|chore|style|revert)"
    r"(?:\([a-z0-9][a-z0-9._/-]*\))?!?: \S[^\r\n]*"
)
SHA = re.compile(r"[0-9a-f]{40}")


@dataclass(frozen=True)
class PullRequest:
    title: str
    base: str
    head: str

    @classmethod
    def from_event(cls, event: Path) -> "PullRequest":
        pull_request = json.loads(event.read_text(encoding="utf-8"))["pull_request"]
        base = pull_request["base"]["sha"]
        head = pull_request["head"]["sha"]
        title = pull_request["title"]
        if not SHA.fullmatch(base) or not SHA.fullmatch(head):
            raise ValueError("expected full Git commit IDs")
        if not isinstance(title, str):
            raise ValueError("expected a pull request title")
        return cls(title, base, head)


@dataclass(frozen=True)
class Commit:
    sha: str
    parents: tuple[str, ...]
    subject: str


def git(*args: str) -> bytes:
    return subprocess.check_output(["git", *args])


def valid_subject(subject: str) -> bool:
    return (
        len(subject) <= 72
        and subject == subject.strip()
        and SUBJECT.fullmatch(subject) is not None
    )


def commits_between(base: str, head: str) -> list[Commit]:
    log = git("log", "--reverse", "--format=%H%x09%P%x09%s", f"{base}..{head}", "--")
    commits = []
    for line in log.decode("utf-8", errors="replace").split("\n"):
        if line:
            sha, parents, subject = line.split("\t", 2)
            commits.append(Commit(sha, tuple(parents.split()), subject))
    return commits


def changed_lines(revisions: str) -> int:
    stats = git(
        "diff", "--numstat", "-z", "--no-renames", "--no-ext-diff",
        "--no-textconv", revisions, "--",
    )
    total = 0
    for entry in stats.split(b"\0"):
        if entry:
            added, deleted, _ = entry.split(b"\t", 2)
            if added != b"-":
                total += int(added) + int(deleted)
    return total


def violations(pull_request: PullRequest) -> list[str]:
    problems = []
    if not valid_subject(pull_request.title):
        problems.append("PR title must follow Conventional Commits and fit in 72 characters.")

    commits = commits_between(pull_request.base, pull_request.head)
    if len(commits) > MAX_COMMITS:
        problems.append(f"PR has {len(commits)} commits. Limit is {MAX_COMMITS}.")

    lines = changed_lines(f"{pull_request.base}...{pull_request.head}")
    if lines > MAX_LINES:
        problems.append(f"PR changes {lines} text lines. Limit is {MAX_LINES}.")

    for commit in commits:
        label = f"Commit {commit.sha[:12]}"
        if len(commit.parents) != 1:
            problems.append(f"{label} must have one parent. Rebase the branch.")
            continue
        if not valid_subject(commit.subject):
            problems.append(f"{label} needs a Conventional Commits subject of up to 72 characters.")
        lines = changed_lines(f"{commit.parents[0]}..{commit.sha}")
        if lines > MAX_LINES:
            problems.append(f"{label} changes {lines} text lines. Limit is {MAX_LINES}.")
    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("event", type=Path, help="GitHub pull request event JSON")
    args = parser.parse_args()
    try:
        problems = violations(PullRequest.from_event(args.event))
    except (OSError, TypeError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        print(f"Could not check the pull request: {error}", file=sys.stderr)
        return 1
    for problem in problems:
        print(problem, file=sys.stderr)
    return int(bool(problems))


if __name__ == "__main__":
    raise SystemExit(main())
