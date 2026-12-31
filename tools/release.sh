#!/bin/bash
# Makes a nightly the stable release: tools/release.sh COMMIT NOTES.md. `sofya --version` says the commit. Nothing is built again:
# the files are those of that night, which GitHub keeps for 90 days, and the version is the one in its Cargo.toml. With `--dry-run`
# at the end it stops before it publishes.
set -euo pipefail
cd "$(dirname "$0")/.."
die() { echo "release.sh: $*" >&2; exit 1; }
[[ $# -ge 2 && -s $2 ]] || die "usage: tools/release.sh COMMIT NOTES.md [--dry-run]"
notes=$2
git fetch --quiet --force --tags origin main
commit=$(git rev-parse --verify --quiet "$1^{commit}") || die "there's no commit $1"
git merge-base --is-ancestor "$commit" origin/main || die "$1 isn't in main"
version=$(git show "$commit:Cargo.toml" | sed -n 's/^version = "\(.*\)"/\1/p')
! git rev-parse --verify --quiet "refs/tags/v$version" > /dev/null || die "$version is out already"

# Only complete runs from main. The files of a run for a pull request may be anything, whatever they're called.
run=
for event in schedule workflow_dispatch; do
  run+=$(gh api "repos/{owner}/{repo}/actions/workflows/nightly.yml/runs?branch=main&event=$event&status=success&head_sha=$commit" \
    --jq '.workflow_runs[] | .id')$'\n'
done
files=$(mktemp -d)
trap 'rm -rf "$files"' EXIT
found=
for id in $run; do # a run with nothing new succeeds too, but has no files
  if gh run download "$id" --name release --dir "$files" 2> /dev/null; then found=yes && break; fi
done
[[ -n $found ]] || die "no nightly of $1 has its files on GitHub. Those that were: gh run list --workflow nightly.yml"
(cd "$files" && shasum -a 256 --check --quiet SHA256SUMS)

echo "v$version, from $commit:"
cat "$files/SHA256SUMS" "$notes"
[[ ${3:-} != --dry-run ]] || exit 0
gh release create "v$version" "$files"/* --target "$commit" --title "Sofya $version" --notes-file "$notes" --latest
echo "Now main takes the next number, in Cargo.toml, or tonight's nightly stops: change it, run cargo check, commit."
