#!/bin/sh
# Checks that commit subjects follow Conventional Commits
# (https://www.conventionalcommits.org/en/v1.0.0/).
#
# Usage: tools/ci/check-commits.sh [BASE]
#   BASE: commits after this ref are checked (default: origin/dev, then dev).
# Merge commits are skipped. Only the commits the branch adds are checked, and
# never those older than this script: the earlier (French) history stays as it
# is.
set -eu

base=${1:-}
if [ -z "$base" ]; then
  for ref in origin/dev forgejo/dev dev; do
    if git rev-parse -q --verify "$ref" >/dev/null; then base=$ref; break; fi
  done
fi
[ -n "$base" ] || { echo "check-commits: no base ref found" >&2; exit 2; }

types='feat|fix|perf|refactor|test|docs|build|ci|chore|style|revert'
pattern="^($types)(\([a-z0-9._/-]+\))?!?: [^ ].{0,99}\$"

# Commits that came before this script are not checked.
older=
intro=$(git log --diff-filter=A --format=%H -- tools/ci/check-commits.sh | tail -n 1)
if [ -n "$intro" ] && git rev-parse -q --verify "$intro^" >/dev/null; then older="^$intro^"; fi

bad=0
for sha in $(git rev-list --no-merges "$base..HEAD" $older); do
  subject=$(git log -1 --format=%s "$sha")
  if ! printf '%s\n' "$subject" | grep -Eq "$pattern"; then
    echo "✗ $(git rev-parse --short "$sha") $subject"
    bad=$((bad + 1))
  fi
done

if [ "$bad" -gt 0 ]; then
  echo
  echo "$bad commit(s) do not follow Conventional Commits, e.g. 'fix(shares): keep deleted files deleted'."
  echo "See CONTRIBUTING.md. Reword them with 'git rebase -i $base'."
  exit 1
fi
echo "✓ commit messages follow Conventional Commits"
