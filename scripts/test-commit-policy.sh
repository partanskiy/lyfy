#!/usr/bin/env bash
set -euo pipefail

checker=$(realpath "$(dirname "${BASH_SOURCE[0]}")/check-commits.sh")
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT

cd "$fixture"
git init --quiet --initial-branch=main
git config user.name 'Fixture Author'
git config user.email 'fixture@example.com'
git config commit.gpgsign false
git config core.hooksPath /dev/null
git commit --quiet --allow-empty -m 'chore: initialize fixture'
base=$(git rev-parse HEAD)

printf 'content\n' > example.txt
git add example.txt
git commit --quiet -m 'feat(example)!: add initial content'
bash "$checker" --range "$base..HEAD"

git commit --quiet --allow-empty -m 'Work in progress'
if bash "$checker" --range "$base..HEAD" 2> error.txt; then
    echo 'Accepted a non-Conventional Commit in a PR range.' >&2
    exit 1
fi
grep -q 'Expected a Conventional Commit subject' error.txt

git reset --quiet --hard HEAD^
seq 301 > large.txt
git add large.txt
git commit --quiet -m 'feat(example): add an oversized file'
if bash "$checker" --range "$base..HEAD" 2> error.txt; then
    echo 'Accepted an oversized commit in a PR range.' >&2
    exit 1
fi
grep -q 'Commit is too large' error.txt
