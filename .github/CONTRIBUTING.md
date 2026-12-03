# Branches, commits, and pull requests

Keep each branch focused on one purpose and each commit focused on one logical
change. Use a short imperative summary in commit subjects and PR titles. The
format is `type(scope): summary`, such as `fix(csv): preserve empty fields`.
The scope is optional. Use `!` before the colon for a breaking change and
explain it in the commit body. Subjects and titles have a 72-character limit.

Allowed types are `feat`, `fix`, `docs`, `refactor`, `perf`, `test`, `build`,
`ci`, `chore`, `style`, and `revert`. Scopes use lowercase ASCII letters,
digits, dots, underscores, slashes, and hyphens and begin with a letter or digit.

A PR can contain at most eight commits and 400 added plus deleted text lines.
Each commit has the same 400-line limit. The PR diff starts at its merge base.
Renames count as deletions and additions. Binary files have no text line count.
Split work that exceeds a limit into independently reviewable PRs. Rebase when
updating from `main` so the branch contains no merge commits.

A non-author reviewer with repository write access must approve before merge.
Keep the branch up to date with `main` and wait for `pr-policy` and `tests` to pass.
Commits pushed after approval require a fresh review. Use squash merge and keep
the validated PR title as the squash subject. Contributors with write access
can opt in to GitHub auto-merge while these requirements are pending.

The required `tests` job runs the contributor policy suite and the blueprint's
`make check`, `make demo`, and `make coverage` targets. Run the policy tests locally
with `cd .github/policy && python3 -m unittest discover -v`.
